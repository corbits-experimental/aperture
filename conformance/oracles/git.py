"""What Git says about the cases: git.py PROJECT, whose folders are cases that
were committed one after another. `touched` and `asked` are the commits that
`git log -L` finds for the lines of a function, `file` those of `git log
--follow`, `blame` the authors of its lines. Functions are found by Python's
parser, or in the other languages by the braces, which the cases keep simple."""
import ast, os, re, subprocess, sys, collections, types, tempfile
root = sys.argv[1]
def git(*a):
    return subprocess.run(['git', *a], cwd=root, check=True, capture_output=True, text=True, env=os.environ | {'GIT_CONFIG_GLOBAL': '/dev/null', 'GIT_CONFIG_SYSTEM': '/dev/null'}).stdout
def functions(p, t=None):
    if t is None: t = open(os.path.join(root, p)).read()
    if p.endswith('.py'):
        for n in ast.walk(ast.parse(t)):
            if isinstance(n, ast.FunctionDef): yield n.name, min([n.lineno] + [d.lineno for d in n.decorator_list]), n.end_lineno
        return
    l = t.split('\n')
    for i, x in enumerate(l):
        m = re.search(r'\b(?:function|func|fn)\s+(?:\([^)]*\)\s*)?(\w+)', x)
        if m: yield m[1], i + 1, i + 1 if x.rstrip().endswith('}') else next(j + 1 for j in range(i + 1, len(l)) if l[j].rstrip() == re.match(r'\s*', x)[0] + '}')
def subjects(s): return {l[5:].replace(' ', '_') for l in s.split('\n') if l.startswith('@@S: ' + c + '/')}   # `--follow` takes equal files of other cases for copies
def say(sure, maybe): return ' '.join(sorted(sure) + ['maybe=' + x for x in sorted(maybe - sure)])
# What the names in a Python function stand for once its module has run: the
# text of each function that it uses, and the constants.
USED = """import sys, inspect, importlib
sys.path.insert(0, sys.argv[1]); f = getattr(importlib.import_module(sys.argv[2]), sys.argv[3])
for x in f.__code__.co_names:
    if x in f.__globals__: v = f.__globals__[x]; print(x, repr(inspect.getsource(v) if inspect.isfunction(v) else v.__name__ if inspect.ismodule(v) else v), sep=chr(9))"""
def stands_for(rev, p, name):
    with tempfile.TemporaryDirectory() as d:
        for l in git('ls-tree', '-r', '--name-only', rev, c + '/').split():
            if l.endswith('.py'): os.makedirs(os.path.dirname(os.path.join(d, l)), exist_ok=True); open(os.path.join(d, l), 'w').write(git('show', f'{rev}:{l}'))
        r = subprocess.run([sys.executable, '-c', USED, os.path.join(d, c), p[len(c) + 1:-3].replace('/', '.'), name], check=True, capture_output=True, text=True)
        return dict(l.split('\t', 1) for l in r.stdout.splitlines())
# Where the Go compiler finds a call that no longer fits, by the function.
def broken(rev, folder):
    with tempfile.TemporaryDirectory() as d:
        l = [f for f in git('ls-tree', '--name-only', rev, folder + '/').split() if f.endswith('.go')]
        for f in l: open(os.path.join(d, os.path.basename(f)), 'w').write(git('show', f'{rev}:{f}'))
        r = subprocess.run(['go', 'build', '-o', os.devnull, *map(os.path.basename, l)], cwd=d, capture_output=True, text=True, env=os.environ | {'GO111MODULE': 'off'})
        got = collections.defaultdict(set)
        for f, n, name in re.findall(r'(\w+\.go):(\d+):\d+: (?:(?:not enough|too many) arguments in call to|undefined:) (?:\w+\.)?(\w+)', r.stderr): got[name].add(f'{folder}/{f}:{n}')
        return got
# What each commit did to functions, by their text without comments and layout.
def code(p, t):
    got = {}
    for name, a, b in functions(p, t):
        l = [re.sub(r'(#|//).*', '', x) for x in t.split('\n')[a - 1:b]]
        k = next(i for i, x in enumerate(l) if re.search(r'\b(function|func|fn|def)\b|\b' + name + r'\(', x))
        plain = lambda x: re.sub(r'\s+', '', re.sub(r'(?<!\w)' + name + r'(?!\w)', '@', x))
        # The declaration ends where the body begins.
        # What decorates it is a part of it.
        head = ' '.join(l[:k]) + re.match(r'(.*?)(?:\{\s*$|\{ .*\}\s*$|:\s*$|$)', l[k])[1]
        n = sum(k.split('#')[0] == name for k in got)
        got[f'{name}#{n}' if n else name] = (plain(head), plain(' '.join(l)), '\n'.join(t.split('\n')[a - 1:b]))
    return got
did = collections.defaultdict(dict); came = {}; same_text = set(); commit = {}
for line in git('log', '--no-merges', '--format=%H %s').strip().split('\n'):
    h, subject = line.split(' ', 1); c = subject.split('/')[0]
    commit[subject.replace(' ', '_')] = h
    if subprocess.run(['git', 'rev-parse', '-q', '--verify', h + '^'], cwd=root, capture_output=True).returncode: continue
    old, new = {}, {}
    for l in git('diff-tree', '-r', '-M', '--name-status', h + '^', h).strip().split('\n'):
        if not l: continue
        s, *ps = l.split('\t'); a, b = ps[0], ps[-1]
        if s[0] == 'R': print(c, 'diff', f'{subject}:{b}:file'.replace(' ', '_'), 'file', 'renamed' if a.rpartition('/')[0] == b.rpartition('/')[0] else 'moved', sep='\t')
        if s[0] != 'A': old |= {(b if s[0] == 'R' else a, n): v for n, v in code(a, git('show', f'{h}^:{a}')).items()}
        if s[0] != 'D': new |= {(b, n): v for n, v in code(b, git('show', f'{h}:{b}')).items()}
    # Python itself runs both versions of a file.
    for l in git('diff-tree', '-r', '--name-only', '--diff-filter=M', h + '^', h).split():
        if not l.endswith('.py'): continue
        lost = {k[1] for k in old if k[0] == l and '#' not in k[1]} - {k[1] for k in new}
        if not lost and 'class ' not in git('show', f'{h}^:{l}'): continue
        was, now = ({}, {})
        try: [exec(git('show', f'{r}:{l}'), n) for r, n in ((h + '^', was), (h, now))]
        except (ImportError, KeyError, NameError): continue
        for k in sorted(lost & was.keys()):
            try: there = k in now or bool(now['__getattr__'](k))
            except (KeyError, AttributeError): there = False
            print(c, 'offered', f'{subject}:{l}:{k}'.replace(' ', '_'), k, 'still' if there else 'gone', sep='\t')
        for k, v in was.items():
            if not isinstance(v, type) or v.__module__ != 'builtins' or not isinstance(now.get(k), type): continue
            for m in vars(v):
                if isinstance(vars(v)[m], types.FunctionType) and m not in vars(now[k]): print(c, 'offered', f'{subject}:{l}:{k}.{m}'.replace(' ', '_'), m, 'still' if hasattr(now[k], m) else 'gone', sep='\t')
    # Which files the imports of a script lead to; Git knows what is there.
    def leads(r, p):
        there = set(git('ls-tree', '-r', '--name-only', r, c + '/').split('\n'))
        return {t for x in re.findall(r"from '(\.[^']+)'", git('show', f'{r}:{p}')) if (t := os.path.normpath(os.path.join(os.path.dirname(p), x))) in there}
    for l in git('diff-tree', '-r', '--name-only', '--diff-filter=M', h + '^', h).split():
        if not l.endswith('.ts'): continue
        a, b = leads(h + '^', l), leads(h, l)
        print(c, 'imports', f'{subject}:{l}'.replace(' ', '_'), l, ' '.join(sorted(['new=' + x for x in b - a] + ['gone=' + x for x in a - b])) or 'nothing', sep='\t')
    # Functions that nothing asks for by name, read by Python's parser: before
    # and after, by files of tests and by others.
    by = {}
    def asked(r):
        users = collections.defaultdict(set)
        for l in git('ls-tree', '-r', '--name-only', r, c + '/').split():
            if not l.endswith('.py'): continue
            for top in ast.parse(git('show', f'{r}:{l}')).body:
                own = top.name if isinstance(top, ast.FunctionDef) else None
                for n in ast.walk(top):
                    if not isinstance(n, (ast.Name, ast.Attribute)) or not isinstance(n.ctx, ast.Load): continue
                    name = n.id if isinstance(n, ast.Name) else n.attr
                    # That it calls itself is no use of it.
                    if name != own: users[name].add(('tests' if os.path.basename(l).startswith('test_') else 'code', own))
        by.clear(); by.update({n: {o for _, o in v} for n, v in users.items()})
        return {n: 'code' if any(k == 'code' for k, _ in v) else 'tests' for n, v in users.items()}
    if any(k[0].endswith('.py') for k in new) and {k[0] for k in old} == {k[0] for k in new}:
        a, b = asked(h + '^'), asked(h)
        mine = sorted(k for k in new if '#' not in k[1] and os.path.dirname(k[0]) == c and not os.path.basename(k[0]).startswith('test_'))
        left = {n for k in mine for n in [k[1]] if k in old and (a.get(n) and not b.get(n) or a.get(n) == 'code' and b.get(n) == 'tests')}
        # What only those use goes with them, and so on.
        along = set()
        while more := {n for _, n in mine if n not in left | along and by.get(n) and by[n] <= left | along}: along |= more
        for p, name in mine:
            was, now = a.get(name) if (p, name) in old else 'absent', b.get(name)
            print(c, 'lost', f'{subject}:{p}:{name}'.replace(' ', '_'), name, 'new' if was == 'absent' and not now else 'new_for_tests' if was == 'absent' and now == 'tests' else 'last' if was in ('code', 'tests') and not now else 'tests' if was == 'code' and now == 'tests' else 'along' if name in along else 'nothing', sep='\t')
    # Several of one name: those that are the same go together, then by order.
    for p, name in {(k[0], k[1].split('#')[0]) for d in (old, new) for k in d if '#' in k[1]}:
        a, b = ([d.pop(k) for k in list(d) if k[0] == p and k[1].split('#')[0] == name] for d in (old, new))
        for x in list(a):
            if y := next((y for y in b if y[:2] == x[:2]), None): a.remove(x); b.remove(y); d = f'{name}#={len(old)}'; old[p, d] = x; new[p, d] = y
        for d, v in ((old, a), (new, b)): d.update({(p, f'{name}#{i}'): x for i, x in enumerate(v)})
    at = lambda k: f'{subject}:{k[0]}:{k[1].split("#")[0]}'.replace(' ', '_')
    told = {k: 'nothing' if old[k][:2] == new[k][:2] else 'signature' if old[k][0] != new[k][0] else 'modified' for k in old.keys() & new.keys()}
    gone, fresh = old.keys() - new.keys(), new.keys() - old.keys()
    for g in sorted(gone):
        same = [f for f in fresh if f not in told and old[g][1] == new[f][1]]
        if same: f = min(same, key=lambda f: (f[1] != g[1], f)); told[f] = 'moved' if f[0] != g[0] else 'renamed'; came[h, f] = g
        else: told[g] = 'removed'
    for f in fresh: told.setdefault(f, 'added')
    for p, name in sorted(k for k, v in told.items() if k[0].endswith('.go') and '#' not in k[1] and v in ('signature', 'removed')):
        there = {x for x in broken(h, os.path.dirname(p)).get(name, ()) if x.split(':')[0] != p}
        print(c, 'behind', at((p, name)), name, ' '.join(sorted(there)) or 'nothing', sep='\t')
    for p, name in sorted(k for k, v in told.items() if k[0].endswith('.rs') and '#' not in k[1] and v == 'signature'):
        print(c, 'declared', at((p, name)), name, re.sub(r'^pub(\([a-z]+\))?', '', new[p, name][0].replace('@', name)), sep='\t')
    for f in fresh:
        if told[f] != 'moved' or not f[0].endswith('.py') or '#' in f[1]: continue
        g = came[h, f]; was, now = stands_for(h + '^', *g), stands_for(h, *f)
        print(c, 'rebound', at(f), f[1], ' '.join(sorted(x for x in was if x in now and was[x] != now[x])) or 'nothing', sep='\t')
    for k, v in told.items(): did[k][subject.replace(' ', '_')] = v
    same_text |= {(h, k) for k in old.keys() & new.keys() if old[k][2] == new[k][2]}
    several = collections.defaultdict(set)
    for k, v in told.items(): several[at(k), k[1].split('#')[0]].add(v)
    for (k, n), v in several.items(): print(c, 'diff', k, n, ' '.join(sorted(v - {'nothing'} or v)), sep='\t')
def history(rev, p, name, a, b):
    """Commits for sure and perhaps: `-L` goes by lines alone, so it takes a
    function that stands elsewhere now for a new one, and one in the place of
    another for that. Text that was moved or renamed as it is stays the same."""
    seen = [l[5:].replace(' ', '_') for l in git('log', '-M', '--format=@@S: %s', f'-L{a},{b}:{p}', rev).split('\n') if l.startswith('@@S: ')]
    sure, maybe = set(seen), set()
    for s in seen:
        if (commit.get(s), (p, name)) in same_text: sure.discard(s); maybe.add(s)
    for s, v in did[p, name].items():
        if v == 'added' and s in seen and len([x for x in did[p, name].values() if x == 'added']) == 1: late = set(seen[seen.index(s) + 1:]); sure -= late; maybe |= late
        if v in ('added', 'modified', 'signature', 'moved', 'renamed') and rev == 'HEAD': (sure if v != 'added' or not sure - {s} else maybe).add(s)
        g = came.get((commit[s], (p, name)))
        if g:
            old = commit[s] + '^'
            x, y = next((x, y) for n, x, y in functions(g[0], git('show', f'{old}:{g[0]}')) if n == g[1])
            u, w = history(old, *g, x, y); sure = {t for t in sure if t == s or t in seen[:seen.index(s)]} | u if s in seen else sure | u; maybe |= w
    return sure, maybe - sure
for p in git('ls-files').split():
    c = p.split('/')[0]
    # What else had this path before; and commits that only moved the file.
    follow, plain = subjects(git('log', '--follow', '--format=@@S: %s', '--', p)), subjects(git('log', '--format=@@S: %s', '--', p))
    # It also takes a file that is much like another for a copy of that.
    if subjects(git('log', '--follow', '--diff-filter=C', '--format=@@S: %s', '--', p)): follow, plain = follow & plain, follow | plain
    print(c, 'file', p, '-', say(follow, plain), sep='\t')
    moved = subjects(git('log', '--follow', '-M', '--diff-filter=R', '--format=@@S: %s', '--', p))
    names = collections.Counter(n for n, _, _ in functions(p))
    for name, a, b in functions(p):
        if names[name] > 1: continue
        # `-L` ends where the function was last added: what added or took away one of that name before may be told, too.
        before = subjects(git('log', '--format=@@S: %s', '--pickaxe-regex', '-S', r'(function|def|fn|func) (.*[^A-Za-z0-9_])?' + name + r'\(', '--', p))
        sure, maybe = history('HEAD', p, name, a, b); s = say(sure, maybe | moved | before)
        for f in ('touched', 'asked'): print(c, f, f'{p}:{name}', name, s, sep='\t')
        who = collections.Counter(l[7:] for l in git('blame', '--line-porcelain', f'-L{a},{b}', '--', p).split('\n') if l.startswith('author '))
        print(c, 'blame', f'{p}:{name}', name, ' '.join(sorted(f'{w}={n}' for w, n in who.items())), sep='\t')
