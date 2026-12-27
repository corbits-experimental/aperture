"""questions.py PROJECT NOW.json [OLD.json REV] --lang go|ts [--in DIR] [--each N] [--seed S]:
questions about a whole code base, with answers that a compiler or Git gives.

NOW.json and OLD.json are what facts.go or facts.cjs prints, OLD.json in a work
tree of REV. Prints one JSON a line: id, kind, ask, and answer, a set.

A question is only kept if all fair ways to read it have the same answer: calls
or any use, with or without what an interface lets happen. So whoever answers
is never wrong for reading it in another way."""
import argparse, collections, hashlib, json, re, subprocess
a = argparse.ArgumentParser(); a.add_argument('project'); a.add_argument('facts', nargs='+')
a.add_argument('--lang', required=True); a.add_argument('--in', dest='within', default=''); a.add_argument('--each', type=int, default=3); a.add_argument('--seed', default='1')
o = a.parse_args(); G = collections.defaultdict
FILE, LINE, END, NAME, KIND, EXPORTED, TEST = range(7)
class Facts:
    def __init__(s, path):
        d = json.load(open(path)); s.defs = d['defs']; s.imports = d['imports']; s.implements = d['implements']
        s.calls, s.uses, s.loose = G(set), G(set), G(set); s.via = G(set)
        for name, to in (('calls', s.calls), ('uses', s.uses)):
            for e in d[name]:
                if e[0] >= 0 and e[0] != e[1]: to[e[1]].add(e[0])
                elif e[0] < 0: s.loose[e[1]].add(e[2] if len(e) > 2 else '')
        for m, t in d['dispatch']: s.via[t].add(m)
        s.fn = [i for i, x in enumerate(s.defs) if x[KIND] in ('function', 'method')]
        # Functions in functions, and what only another machine builds.
        s.inner = {i for i in s.fn if not s.defs[i][7] and (o.lang == 'go' or s.defs[i][KIND] == 'function')}
        # Methods that a call may mean whose receiver the oracle cannot tell.
        odd = set(d.get('unknown', [])); s.odd = {i for i in s.fn if s.defs[i][KIND] == 'method' and s.defs[i][NAME].split('.')[-1] in odd}
        s.count = collections.Counter((x[FILE], x[NAME].split('.')[-1]) for x in s.defs)
    def show(s, i): return s.defs[i][FILE] + '#' + s.defs[i][NAME]
    def reach(s, i, back, via):
        """All that gets to `i`, not counting itself."""
        seen, todo = set(), [i]
        while todo:
            x = todo.pop()
            for y in back[x] | (s.via[x] if via else set()):
                if y not in seen: seen.add(y); todo.append(y)
        return {x for x in seen if s.defs[x][KIND] != 'signature' and x != i}
    def sure(s, i):
        """What reaches `i` in every reading, or None if they differ."""
        r = s.reach(i, s.calls, False)
        return r if all(r == s.reach(i, *w) for w in ((s.uses, False), (s.calls, True), (s.uses, True))) and not s.loose.get(i) and not any(s.loose.get(x) for x in r) and not (r | {i}) & (s.inner | s.odd) else None
now = Facts(o.facts[0]); old, rev = (Facts(o.facts[1]), o.facts[2]) if len(o.facts) > 2 else (None, None)
def git(*x): return subprocess.run(['git', '-C', o.project, *x], capture_output=True, text=True, check=True).stdout
def text(rev, path, cache={}):
    if (rev, path) not in cache: cache[rev, path] = git('show', f'{rev}:{path}').split('\n')
    return cache[rev, path]
def body(facts, i, rev): d = facts.defs[i]; return '\n'.join(text(rev, d[FILE])[d[LINE] - 1:d[END]])
here = lambda p: p.startswith(o.within) if o.within else True
folder = lambda p: p.rsplit('/', 1)[0] if '/' in p else '.'
FUN = 'path/to/file#name for a function and path/to/file#Type.name for a method'
ONLY = 'path/to/file#name'
out = G(list)
def ask(kind, q, answer, form):
    answer = sorted(set(answer)); out[kind].append(dict(kind=kind, ask=f'{q} Give every one, as {form}.', answer=answer))
defs = now.defs
clear = lambda i: now.count[defs[i][FILE], defs[i][NAME].split('.')[-1]] == 1
# What gets to a function, and which tests do.
for i in now.fn:
    d = defs[i]
    if d[TEST] or not here(d[FILE]) or not clear(i): continue
    r = now.sure(i)
    if not r: continue
    plain = {x for x in r if not defs[x][TEST]}; deep = plain - now.calls[i]
    if 8 <= len(plain) <= 30 and len(deep) >= 5 and len({defs[x][FILE] for x in plain}) >= 3 and all(clear(x) for x in plain):
        ask('impact', f'I want to change what `{d[NAME]}` in {d[FILE]} returns. Which functions and methods call it, directly or through any number of others? Leave out code in test files.', map(now.show, plain), FUN)
    tests = {x for x in r if defs[x][TEST] and re.match('Test[A-Z_]', defs[x][NAME])}
    if o.lang == 'go' and 5 <= len(tests) <= 25 and len(tests - now.calls[i]) >= 4 and len({defs[x][FILE] for x in tests}) >= 2:
        ask('tests', f'Which `Test…` functions run `{d[NAME]}` in {d[FILE]}, directly or through any number of other functions?', map(now.show, tests), ONLY)
# What fits an interface.
fits = G(set)
for t, i in now.implements:
    if not defs[t][TEST]: fits[i].add(t)
for i, ts in fits.items():
    if 5 <= len(ts) <= 25 and not defs[i][TEST] and len({folder(defs[t][FILE]) for t in ts}) >= 2:
        ask('implements', f'Which types of this project implement the interface `{defs[i][NAME]}` of {defs[i][FILE]}, with a value or a pointer receiver, also by embedding? Leave out test files, interfaces, generic types, and types that get one of the methods from outside this project.', map(now.show, ts), 'path/to/file#Type')
# What nobody uses.
idle = G(set)
for i in now.fn:
    d = defs[i]
    if d[KIND] != 'function' or not d[EXPORTED] or d[TEST] or not here(d[FILE]) or i in now.inner or d[NAME] in ('main', 'init') or '/' not in d[FILE]: continue
    users = {defs[x][FILE] for x in now.uses[i] if not defs[x][TEST]} | {f for f in now.loose.get(i, ()) if f and not re.search(r'(^|/)(tests?|__tests__|e2e)/|\.(test|spec)\.|_test\.go$', f)}
    if '' in now.loose.get(i, ()): continue
    if not users: idle[folder(d[FILE]) if o.lang == 'go' else '/'.join(d[FILE].split('/')[:4])].add(i)
for d, v in idle.items():
    named = [i for i in v if len(re.findall(r'\b%s\b' % re.escape(defs[i][NAME]), '\n'.join(text('HEAD', defs[i][FILE])))) == 1]
    if 4 <= len(v) <= 20 and not any(x[FILE].startswith(d + '/') and '/' not in x[FILE][len(d) + 1:] and not x[7] for x in defs if o.lang == 'go') and (o.lang == 'go' or len(named) == len(v)):
        ask('unused', f'Which exported functions (not methods) that are defined in {d}/{" itself, not in its subdirectories," if o.lang == "go" else " or below"} does no code outside of test files use, not even in their own file?', map(now.show, v), ONLY)
# Files: who comes to load one, and circles.
if o.lang == 'ts':
    for only in (True, False):
        back = G(set)
        for f, t, types in now.imports:
            if f != t and not (only and types): back[t].add(f)
        def up(t):
            seen, todo = set(), [t]
            while todo:
                for y in back[todo.pop()]:
                    if y not in seen: seen.add(y); todo.append(y)
            return seen
        ups = {t: up(t) for t in list(back) if here(t)}
        if only: strict = ups; continue
        T = re.compile(r'(^|/)(tests?|__tests__|e2e)/|\.(test|spec)\.')
        for t, v in ups.items():
            v = {x for x in v if not T.search(x)}
            if t not in v and 8 <= len(v) <= 30 and len(v - back[t]) >= 5 and v == {x for x in strict.get(t, ()) if not T.search(x)}:
                ask('importers', f'Which files import {t}, directly or through any number of other files? Leave out test files.', v, 'path/to/file')
        rings = {frozenset(x for x in ups[t] if t in ups.get(x, ())) for t in ups if t in ups[t]}
        firm = {frozenset(x for x in strict[t] if t in strict.get(x, ())) for t in strict if t in strict[t]}
        for r in rings & firm:
            if 3 <= len(r) <= 25: ask('cycles', f'{sorted(r)[0]} is in a circle of imports. Which files are in circles with it, that is, import it directly or through others and are also imported by it, directly or through others? Count it, too.', r, 'path/to/file')
# What one directory uses of another.
cross = G(set)
for t, v in now.uses.items():
    if defs[t][TEST] or defs[t][KIND] not in ('function',): continue
    for f in v:
        x, y = folder(defs[f][FILE]), folder(defs[t][FILE])
        if x != y and not defs[f][TEST] and here(x) and here(y): cross[x, y].add(t)
for (x, y), v in cross.items():
    if 6 <= len(v) <= 25 and not any(z in now.loose for z in v) and len({defs[z][FILE] for z in v}) >= 2 and not v & now.inner:
        ask('between', f'Which functions (not methods) that are defined in {y}/ does code in {x}/ use? Look at these two directories themselves, not at their subdirectories, and leave out test files.', map(now.show, v), ONLY)
if old:
    key = lambda f, i: (f.defs[i][FILE], f.defs[i][NAME])
    one = lambda f: {k: v[0] for k, v in group(f).items() if len(v) == 1}
    def group(f):
        g = G(list)
        for i in f.fn:
            if not f.defs[i][TEST] and here(f.defs[i][FILE]) and i not in f.inner: g[key(f, i)].append(i)
        return g
    A, B = one(old), one(now); many = {k for f in (old, now) for k, v in group(f).items() if len(v) > 1}
    # The library's surface that is gone.
    homes = lambda f: G(set, {})
    gone = G(set); left = {(folder(k[0]), k[1]) for k in list(B) + list(many)}
    for k, i in A.items():
        if old.defs[i][EXPORTED] and old.defs[i][KIND] == 'function' and (folder(k[0]), k[1]) not in left: gone['/'.join(folder(k[0]).split('/')[:1 if o.lang == 'go' else 3])].add(i)
    # A compiler of Go says nothing about files that are not of its build.
    some = {f.defs[i][FILE].split('/')[0] for f in (old, now) for i in f.inner if not f.defs[i][TEST]} if o.lang == 'go' else set()
    for d, v in gone.items():
        if 5 <= len(v) <= 30 and d not in some: ask('removed', f'Which exported functions (not methods) did directories in {d}/ have at `{rev}`, that the same directory no longer has in any of its files? Leave out test files.', map(old.show, v), ONLY + ', where it was then')
    # Moved as it was.
    where = lambda t: (lambda g: [g[k[1]].append(k[0]) for k in t] and g)(G(list))
    a, b = where(A), where(B); moved = G(set)
    for n in a:
        if len(a[n]) == len(b.get(n, ())) == 1 and a[n] != b[n] and '.' not in n and (a[n][0], n) not in many and body(old, A[a[n][0], n], rev) == body(now, B[b[n][0], n], 'HEAD') and old.defs[A[a[n][0], n]][END] - old.defs[A[a[n][0], n]][LINE] >= 3: moved[''].add(B[b[n][0], n])
    # Grown a lot, in the same file.
    for least in (25, 40, 60, 90, 130):
        v = {B[k] for k in A.keys() & B.keys() if (now.defs[B[k]][END] - now.defs[B[k]][LINE]) - (old.defs[A[k]][END] - old.defs[A[k]][LINE]) >= least}
        if 5 <= len(v) <= 25: ask('grown', f'Which functions and methods{" in " + o.within if o.within else ""} have at least {least} lines more now than at `{rev}`, from the line of the name to the closing brace, and are still in the same file under the same name? Leave out test files.' + (' Count named functions that stand in no other function, and methods of classes, but no constructors, accessors, `#private` methods or functions in object literals.' if o.lang != 'go' else ''), map(now.show, v), FUN); break
    if 4 <= len(moved['']) <= 60: ask('moved', f'Which functions (not methods) with at least 4 lines{" in " + o.within if o.within else ""} are in another file now than at `{rev}`, under the same name and without any change to their text? Leave out test files.', map(now.show, moved['']), ONLY + ', where it is now')
    # Changed, and no test comes there.
    changed = {B[k] for k in A.keys() & B.keys() if body(old, A[k], rev) != body(now, B[k], 'HEAD')}
    if o.lang == 'go':
        by = G(set)
        for i in (i for i in changed if '/' in defs[i][FILE]):
            rs = [now.reach(i, *w) for w in ((now.calls, False), (now.uses, True))]
            t = [any(defs[x][TEST] for x in r) for r in rs]
            by[defs[i][FILE].split('/')[0]].add((i, t[0], t[1]))
        for d, v in by.items():
            hard = {i for i, x, y in v if not y}
            if 5 <= len(hard) <= 25 and all(x == y for _, x, y in v): ask('untested', f'Which functions and methods in {d}/ have changed since `{rev}`, but are reached by no code in test files, not even through other functions? Only those that were in the same file under the same name before.', map(now.show, hard), FUN)
# Files that change together since a day, with a clear edge between the last
# that counts and the next, whichever of its two dates a commit goes by.
days = git('log', '--no-merges', '-1500', '--format=%as').split(); day = days[-1]
def together(how):
    c = [x.split('\n') for x in git('log', '--no-merges', '--name-only', f'--format=%x01%{how}s').split('\x01')[1:]]
    return [{x for x in v[1:] if x} for v in c if v[0] >= day]
logs = [together(how) for how in 'ac']; often = collections.Counter(x for c in logs[0] for x in c); alive = set(git('ls-files').split('\n'))
for f, n in often.items():
    if n < 15 or f not in alive or not here(f) or not re.search(r'\.(go|tsx?|jsx?)$', f): continue
    if git('log', '--follow', '--diff-filter=R', f'--since={day}', '--format=%h', '--', f).strip(): continue
    tops = [collections.Counter(x for c in sets if f in c for x in c if x != f and x in alive).most_common(6) for sets in logs]
    if all(len(t) == 6 and t[4][1] >= t[5][1] + 2 for t in tops) and {x for x, _ in tops[0][:5]} == {x for x, _ in tops[1][:5]}: ask('together', f'Which 5 other files that still exist changed most often in the same commit as {f} since {day}? Merges do not count.', [x for x, _ in tops[0][:5]], 'path/to/file')
rank = lambda q: hashlib.sha256((o.seed + q['ask']).encode()).hexdigest()
for kind, v in out.items():
    seen, n = set(), 0
    for q in sorted(v, key=rank):
        # No two about nearly the same.
        if n >= o.each or any(len(set(q['answer']) & s) * 2 > len(s) for s in map(set, seen)): continue
        seen.add(tuple(q['answer'])); n += 1
        print(json.dumps(dict(id=f'{kind}-{n}', **q)))
import sys; print({k: len(v) for k, v in out.items()}, file=sys.stderr)
