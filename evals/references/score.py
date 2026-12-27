"""score.py TRUTH LINKS [show KIND N]: how the links of the index compare with
the truth. `found` is the share of uses with a definition in the project that
are linked to it; `right` the share of links that lead to it, among uses that
the truth knows. `file`, `package` and `beyond` split the uses by how far away
the definition is: in the same file, the same package, or another one. With `show`, some of the misses and mistakes."""
import sys, collections, random
def rows(p): return [l.rstrip('\n').split('\t') for l in open(p) if l.strip()]
truth, links = collections.defaultdict(set), collections.defaultdict(set)
kind, sure = {}, {}
for p, l, c, k, q, n in rows(sys.argv[1]): truth[p, l, c].add((q, n)); kind[p, l, c] = k
for p, l, c, _, s, q, n in rows(sys.argv[2]): links[p, l, c].add((q, n)); sure[p, l, c] = s
import os, functools, re
ROOT = os.path.splitext(sys.argv[2])[0]
@functools.cache
def package(p):
    """The nearest folder that says it is a package; in Go and Python each is."""
    d = os.path.dirname(p)
    if p.endswith(('.go', '.py')): return d
    while d and not any(os.path.exists(os.path.join(ROOT, d, m)) for m in ('Cargo.toml', 'package.json')): d = os.path.dirname(d)
    return d
def far(at, inside):
    q = min(inside)[0]
    return 'file' if any(x[0] == at[0] for x in inside) else 'package' if package(q) == package(at[0]) else 'beyond'
@functools.cache
def text(p):
    try: return open(os.path.join(ROOT, p), errors='replace').read().split('\n')
    except OSError: return []
@functools.cache
def block(p, n):
    """The head of the block that line `n` of a Rust file stands in."""
    v = text(p); i = int(n) - 1
    if not 0 <= i < len(v): return ''
    deep = len(v[i]) - len(v[i].lstrip())
    while i > 0:
        i -= 1; l = v[i]
        if l.strip() and len(l) - len(l.lstrip()) < deep and re.match(r'\s*(pub(\([^)]*\))? )?(unsafe )?(impl|trait|mod|fn)\b', l): return ' '.join(x.strip() for x in v[i:i + 4])
    return ''
def declares(x, g):
    """Rust: `mod a;` stands for the file that it leads to."""
    if x[0] == '-' or g[1] != '1' or not 0 < int(x[1]) <= len(text(x[0])): return False
    m = re.match(r'\s*(?:pub(?:\([^)]*\))? )?mod (\w+);', text(x[0])[int(x[1]) - 1])
    return bool(m) and (g[0].endswith(f'/{m[1]}.rs') or g[0].endswith(f'/{m[1]}/mod.rs'))
def right(to, got):
    """rustdoc names the method of the trait where the index names the one of
    the type at hand, which is the one that runs."""
    if to & got or any(declares(x, g) for x in to for g in got): return True
    ours = [re.match(r'(?:unsafe )?impl\b.*?([A-Za-z_]\w*)(?:<[^{]*?>)? for ', block(*g)) for g in got if g[0].endswith('.rs')]
    return any(m and re.match(r'(pub(\([^)]*\))? )?(unsafe )?trait ' + m[1] + r'\b', block(*x)) for m in ours for x in to if x[0] != '-')
def foreign(to, got):
    """The same for a trait of another project: nothing to compare with."""
    return not {x for x in to if x[0] != '-'} and any(g[0].endswith('.rs') and re.match(r'(?:unsafe )?impl\b.* for ', block(*g)) for g in got)
@functools.cache
def classes():
    """Python: the names of a class's bases, and which class has a line."""
    import ast
    bases, owner = collections.defaultdict(set), {}
    for p in {x[0] for v in truth.values() for x in v if x[0].endswith('.py')}:
        try: tree = ast.parse('\n'.join(text(p)))
        except SyntaxError: continue
        for c in ast.walk(tree):
            if not isinstance(c, ast.ClassDef): continue
            bases[c.name] |= {getattr(b, 'attr', getattr(b, 'id', '')) for b in c.bases}
            for f in c.body:
                if isinstance(f, (ast.FunctionDef, ast.AsyncFunctionDef)): owner[p, str(f.lineno)] = c.name, f.name
    return bases, owner
def overrides(to, got):
    """What ran was a method of a subclass; who only reads the code can name
    the one that it overrides."""
    bases, owner = classes()
    def above(c, seen):
        for b in bases.get(c, ()):
            if b not in seen: seen.add(b); above(b, seen)
        return seen
    return any(g in owner and x in owner and owner[g][1] == owner[x][1] and owner[g][0] in above(owner[x][0], set()) for g in got for x in to)
def variable(got):
    """Python: a variable that holds what ran is as far as names lead."""
    return any(g[0].endswith('.py') and 0 < int(g[1]) <= len(text(g[0])) and re.match(r'\s*[\w.]+\s*(:[^=]+)?=[^=]|\s*(from|import)\b', text(g[0])[int(g[1]) - 1]) for g in got)
t = collections.Counter(); lost, bad = collections.defaultdict(list), collections.defaultdict(list)
for at, to in truth.items():
    k, got = kind[at], links.get(at, set()); inside = {x for x in to if x[0] != '-'}
    if got and foreign(to, got): continue
    if got and not inside and variable(got): continue
    ok = right(inside, got) or bool(got) and (variable(got) or overrides(inside, got))
    for k in (k, 'all') + ((far(at, {x for x in to if x[0] != '-'}),) if any(x[0] != '-' for x in to) else ()):
        if inside: t[k, 'uses'] += 1; t[k, 'found'] += ok
        if inside and not got: lost[k].append(at)
        if got: s = sure[at]; t[k, 'links', s] += 1; t[k, 'right', s] += ok; t[k, 'several'] += len(got) > 1
        if got and not ok: bad[k].append(at)
for k in ('method', 'call', 'field', 'name', 'file', 'package', 'beyond', 'all'):
    if not any(x[0] == k for x in t): continue
    pc = lambda a, b: f'{100 * a / b:5.1f}%' if b else '    -'
    say = '  '.join(f"{s} {t[k, 'links', s]:6} right {pc(t[k, 'right', s], t[k, 'links', s])}" for s in ('scoped', 'heuristic', 'exact') if t[k, 'links', s])
    print(f"{k:7} uses {t[k, 'uses']:6} found {pc(t[k, 'found'], t[k, 'uses'])}   {say}")
if len(sys.argv) > 4:
    random.seed(3); root = sys.argv[5] if len(sys.argv) > 5 else None
    for name, x in (('LOST', lost), ('WRONG', bad)):
        v = x[sys.argv[4]] if sys.argv[4] in x else []
        for at in random.sample(v, min(len(v), int(sys.argv[6]) if len(sys.argv) > 6 else 25)):
            code = open(f'{root}/{at[0]}', errors='replace').read().split('\n')[int(at[1]) - 1].strip()[:150] if root else ''
            print(name, ':'.join(at), code, '| is', sorted(truth[at])[:2], '| got', sorted(links.get(at, []))[:2] if name == 'WRONG' else '')
