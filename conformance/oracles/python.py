"""What Python itself does with the cases: python.py PROJECT, of which every
folder is a case. The case is run (`main.py`, or a `test_*.py`), with every name
and attribute that is read in it wrapped, so that what it was then is known.

Functions, classes and modules know where they are defined. Of other values the
import system and the scopes that the compiler finds (`symtable`) say it: the
first line of the module that gives the name a value."""
import ast, collections, inspect, re, importlib, importlib.util, io, os, subprocess, sys, symtable, types
root = os.path.realpath(sys.argv[1])
if len(sys.argv) == 2:
    cases = sorted(d for d in os.listdir(root) if os.path.isdir(os.path.join(root, d)))
    ps = [(c, subprocess.Popen([sys.executable, '-B', __file__, root, c], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, cwd=root)) for c in cases]
    bad = False
    for c, p in ps:
        o, e = p.communicate(); print(o, end='')
        if p.returncode: bad = True; print(c, e[-1500:], file=sys.stderr)
    sys.exit(bad)
case = sys.argv[2]; sys.path[0] = root
out = collections.defaultdict(set); trees = {}
def put(facet, place, name, *a): out[facet, place, name].update(a)
rel = lambda p: os.path.relpath(os.path.realpath(p), root)
mine = lambda p: bool(p) and os.path.realpath(p).startswith(os.path.join(root, case) + os.sep)

def first(module, name):
    """Where a module gives `name` a value: its file and line, through imports."""
    f = getattr(module, '__file__', None)
    if not mine(f): return 'outside'
    for n in ast.walk(trees[rel(f)]):
        if isinstance(n, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)) and n.name == name and n in trees[rel(f)].body: return f'{rel(f)}:{n.lineno}'
    found = [n.lineno for s in top(trees[rel(f)]) for n in ast.walk(s) if isinstance(n, ast.Name) and isinstance(n.ctx, ast.Store) and n.id == name]
    if found: return f'{rel(f)}:{min(found)}'
    for n in ast.walk(trees[rel(f)]):
        if isinstance(n, ast.ImportFrom):
            for a in n.names:
                if (a.asname or a.name) == name or a.name == '*':
                    m = sys.modules.get(importlib.util.resolve_name('.' * n.level + (n.module or ''), module.__package__))
                    if m is None or m is module: continue
                    if a.name != '*': 
                        if a.name in vars(m) and not isinstance(vars(m)[a.name], types.ModuleType): return first(m, a.name)
                    elif name in vars(m): return first(m, name)
    return None
def top(t):
    """Statements that run in the module itself."""
    for s in t.body:
        if not isinstance(s, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)): yield s
begin = lambda n: min([n.lineno] + [d.lineno for d in getattr(n, 'decorator_list', [])])
def home(v):
    """Where a function, class or module is written."""
    while isinstance(v, (staticmethod, classmethod)) : v = v.__func__
    v = getattr(v, '__func__', v)
    if isinstance(v, types.ModuleType): f = getattr(v, '__file__', None); return f'{rel(f)}:1' if mine(f) else None if f is None and any(mine(os.path.join(p, 'x')) or p == os.path.join(root, case) for p in getattr(v, '__path__', [])) else 'outside'
    if isinstance(v, property): v = v.fget
    if hasattr(v, '__wrapped__'): v = v.__wrapped__
    if isinstance(v, types.FunctionType):
        c = v.__code__
        if not mine(c.co_filename): return 'outside'
        if c.co_name == '<lambda>': return None
        for n in ast.walk(trees[rel(c.co_filename)]):
            if isinstance(n, (ast.FunctionDef, ast.AsyncFunctionDef)) and n.name == c.co_name and min([n.lineno] + [d.lineno for d in n.decorator_list]) == c.co_firstlineno: return f'{rel(c.co_filename)}:{n.lineno}'
        return 'outside'
    if isinstance(v, type):
        m = sys.modules.get(v.__module__); f = getattr(m, '__file__', None)
        if not mine(f) or not hasattr(v, '__firstlineno__'): return 'outside'
        # With decorators, the first line is theirs.
        return next((f'{rel(f)}:{n.lineno}' for n in ast.walk(trees[rel(f)]) if isinstance(n, ast.ClassDef) and n.name == v.__name__ and begin(n) == v.__firstlineno__), 'outside')
    if isinstance(v, (types.BuiltinFunctionType, types.MethodWrapperType, types.MethodDescriptorType, types.WrapperDescriptorType)): return 'outside'
    return None
seen = collections.defaultdict(list)
def see(k, v, *base): seen[k].append((v, *base)); return v
def attr(k, base, name): v = getattr(base, name); seen[k].append((v, base)); return v

class Wrap(ast.NodeTransformer):
    def __init__(self, path, module): self.path, self.module, self.calls = path, module, set()
    def key(self, n, name, line, col): return (self.path, line, col, name, id(n) in self.calls)
    def visit_Call(self, n): self.calls.add(id(n.func)); return self.generic_visit(n) if not (isinstance(n.func, ast.Name) and n.func.id == 'super') else self.args(n)
    def args(self, n): n.args = [self.visit(a) for a in n.args]; return n
    def visit_Name(self, n):
        if not isinstance(n.ctx, ast.Load) or n.id.startswith('__'): return n
        return ast.copy_location(ast.Call(ast.Name('__see__', ast.Load()), [ast.Constant(('name', *self.key(n, n.id, n.lineno, n.col_offset))), n], []), n)
    def visit_Attribute(self, n):
        k = ('attr', *self.key(n, n.attr, n.end_lineno, n.end_col_offset - len(n.attr.encode())))
        n.value = self.visit(n.value)
        if not isinstance(n.ctx, ast.Load) or n.attr.startswith('__'): return n
        return ast.copy_location(ast.Call(ast.Name('__attr__', ast.Load()), [ast.Constant(k), n.value, ast.Constant(n.attr)], []), n)
    # A pattern may only name a class, not compute it.
    def visit_MatchClass(self, n): n.patterns = [self.visit(p) for p in n.patterns]; n.kwd_patterns = [self.visit(p) for p in n.kwd_patterns]; return n
    def visit_MatchValue(self, n): return n
    def visit_AnnAssign(self, n):
        if n.value: n.value = self.visit(n.value)
        n.annotation = self.visit(n.annotation); return n

import builtins; builtins.__see__, builtins.__attr__ = see, attr
from importlib.machinery import SourceFileLoader, FileFinder
class Loader(SourceFileLoader):
    def source_to_code(self, data, path, *, _optimize=-1):
        if not mine(path): return super().source_to_code(data, path)
        t = ast.parse(data); trees[rel(path)] = ast.parse(data)
        return compile(ast.fix_missing_locations(Wrap(rel(path), None).visit(t)), path, 'exec')
    def get_code(self, name): return self.source_to_code(self.get_data(self.path), self.path) if mine(self.path) else super().get_code(name)
find = FileFinder.path_hook((Loader, ['.py']))
def hook(p):
    if os.path.realpath(p or '.') != root and not mine(os.path.join(p, 'x')): raise ImportError
    return find(p)
sys.path_hooks.insert(0, hook); sys.path_importer_cache.clear()
real, sys.stdout = sys.stdout, io.StringIO()
for d, _, fs in os.walk(os.path.join(root, case)):
    for f in sorted(fs):
        if not f.endswith('.py') or f == '__init__.py': continue
        spec = rel(os.path.join(d, f))[:-3].replace(os.sep, '.')
        m = importlib.import_module(spec)
        for n, v in list(vars(m).items()):
            if n.startswith('test_') and callable(v): v()
sys.stdout = real

mods = {rel(m.__file__): m for m in list(sys.modules.values()) if mine(getattr(m, '__file__', None))}
def type_checked(path):
    """What `if TYPE_CHECKING:` imports: it is there for type hints only."""
    got = {}
    for s in ast.walk(trees[path]):
        if isinstance(s, ast.If) and isinstance(s.test, ast.Name) and s.test.id == 'TYPE_CHECKING':
            for n in ast.walk(s):
                if isinstance(n, ast.ImportFrom):
                    for x in n.names:
                        m = importlib.import_module('.' * n.level + n.module, mods[path].__package__); v = home(getattr(m, x.name))
                        if v: got[x.asname or x.name] = v
    return got
def scopes(path):
    """Of each function, by its first line: names that are its own or its parents'."""
    got = {}
    def go(t, up):
        own = {s.get_name() for s in t.get_symbols() if t.get_type() == 'function' and s.is_local()} if t.get_type() != 'module' else set()
        glob = {s.get_name() for s in t.get_symbols() if s.is_global()}
        got.setdefault(t.get_lineno(), []).append((t, own, glob))
        for c in t.get_children(): go(c, t)
    go(symtable.symtable(open(os.path.join(root, path)).read(), path, 'exec'), None); return got
def is_local(path, line, col, name):
    """Whether a name that is read there is a variable of a function."""
    chain = []
    def go(n):
        for c in ast.iter_child_nodes(n):
            if hasattr(c, 'lineno') and not ((begin(c), 0 if getattr(c, 'decorator_list', None) else c.col_offset) <= (line, col) < (c.end_lineno, c.end_col_offset)): continue
            if isinstance(c, (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda, ast.ListComp, ast.SetComp, ast.DictComp, ast.GeneratorExp)): chain.append(c)
            go(c)
    go(trees[path])
    for f in reversed(chain):
        if isinstance(f, (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda)):
            a = f.args; params = [x for x in a.posonlyargs + a.args + a.kwonlyargs + [a.vararg, a.kwarg] if x]
            inbody = f.body if isinstance(f.body, list) else [f.body]
            if isinstance(f, ast.Lambda) or any(begin(b) <= line <= b.end_lineno for b in inbody):
                for x in params:
                    if x.arg == name: return x.lineno
                if any(isinstance(n, (ast.Global,)) and name in n.names for b in inbody for n in ast.walk(b)): return None
                for b in inbody:
                    for n in ast.walk(b):
                        if isinstance(n, ast.Name) and isinstance(n.ctx, ast.Store) and n.id == name: return n.lineno
                        if isinstance(n, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)) and n.name == name and n is not f: return -n.lineno
                        if isinstance(n, ast.ExceptHandler) and n.name == name: return n.lineno
                        if isinstance(n, (ast.MatchAs, ast.MatchStar)) and n.name == name: return n.lineno
        else:
            for g in f.generators:
                for n in ast.walk(g.target):
                    if isinstance(n, ast.Name) and n.id == name: return n.lineno
    return None
def either(module, name):
    """All that a module may define as `name` under a condition."""
    p = rel(module.__file__)
    return [f'{p}:{n.lineno}' for s in trees[p].body if isinstance(s, (ast.If, ast.Try)) for n in ast.walk(s) if isinstance(n, (ast.FunctionDef, ast.ClassDef)) and n.name == name]
def tried(path, name):
    """Whether `name` comes from a module that is not here, and only otherwise from
    another: `try: from fast import f`, `except ImportError: from slow import f`."""
    def gives(b): return [n for s in b for n in ast.walk(s) if isinstance(n, ast.ImportFrom) and any((a.asname or a.name) == name for a in n.names)]
    def there(n):
        try: importlib.import_module('.' * n.level + (n.module or ''), mods[path].__package__); return True
        except ImportError: return False
    return any(isinstance(t, ast.Try) and any(gives(h.body) for h in t.handlers) and any(not there(n) for n in gives(t.body)) for t in ast.walk(trees[path]))
def untold(path, line, col, name):
    """Whether it is a part of a parameter of which no hint says the type."""
    for f in ast.walk(trees[path]):
        if not isinstance(f, (ast.FunctionDef, ast.AsyncFunctionDef)): continue
        free = {a.arg for a in f.args.posonlyargs + f.args.args + f.args.kwonlyargs if not a.annotation} - {'self', 'cls'}
        if any(isinstance(n, ast.Attribute) and isinstance(n.value, ast.Name) and n.value.id in free and (n.end_lineno, n.end_col_offset - len(name.encode())) == (line, col) for n in ast.walk(f)): return True
    return False
def declared(path, line, col, name):
    """What `self.name`, or `x.name` of a parameter `x: Class`, is by its class."""
    for n in ast.walk(trees[path]):
        if not (isinstance(n, ast.Attribute) and isinstance(n.value, ast.Name) and (n.end_lineno, n.end_col_offset - len(name.encode())) == (line, col)): continue
        for f in ast.walk(trees[path]):
            if not isinstance(f, (ast.FunctionDef, ast.ClassDef)) or not f.lineno <= line <= f.end_lineno: continue
            c = getattr(mods[path], f.name, None) if n.value.id == 'self' and isinstance(f, ast.ClassDef) else None
            for x in f.args.args if isinstance(f, ast.FunctionDef) else []:
                if x.arg == n.value.id and isinstance(x.annotation, ast.Name): c = getattr(mods[path], x.annotation.id, None)
            v = getattr(c, name, None) if isinstance(c, type) else None
            if v is not None and home(v): yield home(v)
def given(k, name):
    """Where a class, or one above it, first gives `self.name` a value."""
    for c in k.__mro__:
        f = getattr(sys.modules.get(c.__module__), '__file__', None)
        if not mine(f): continue
        for n in ast.walk(trees[rel(f)]):
            if not isinstance(n, ast.ClassDef) or n.name != c.__name__: continue
            l = [x.lineno for x in ast.walk(n) if isinstance(x, ast.Attribute) and isinstance(x.ctx, ast.Store) and x.attr == name and isinstance(x.value, ast.Name) and x.value.id == 'self']
            if l: return [f'{rel(f)}:{min(l)}']
    return []
for (how, path, line, col, name, call), vs in seen.items():
    a = set()
    own = is_local(path, line, col, name) if how == 'name' else None
    for v, *base in vs:
        h = home(v)
        # A function or class under a name that is not its own is a variable.
        if own and own < 0: a.add(f'{path}:{-own}'); continue
        if how == 'name' and own: a.add(f'local={path}:{own}'); a.add(h) if h else None; continue
        if how == 'attr':
            # A property is what is read, not what it gives.
            try: x = inspect.getattr_static(base[0], name)
            except AttributeError: x = None
            if isinstance(x, property) and home(x): a.add(home(x)); continue
        if h is None or h == 'outside':
            if how == 'name': x = first(mods[path], name); h = x or ('outside' if hasattr(builtins, name) or h else None)
            elif isinstance(base[0], types.ModuleType): h = first(base[0], name) or h
            else:
                # An attribute: the first place that gives it a value, in the class or those above.
                k = base[0] if isinstance(base[0], type) else type(base[0]); h2 = None
                for c in k.__mro__:
                    f = getattr(sys.modules.get(c.__module__), '__file__', None)
                    if not mine(f): continue
                    for n in ast.walk(trees[rel(f)]):
                        if isinstance(n, ast.ClassDef) and n.lineno == getattr(c, '__firstlineno__', 0) or isinstance(n, ast.ClassDef) and n.decorator_list and n.name == c.__name__:
                            l = [x.lineno for b in n.body for x in ([b.target] if isinstance(b, ast.AnnAssign) else b.targets if isinstance(b, ast.Assign) else []) if isinstance(x, ast.Name) and x.id == name]
                            l = l or [x.lineno for x in ast.walk(n) if isinstance(x, ast.Attribute) and isinstance(x.ctx, ast.Store) and x.attr == name and isinstance(x.value, ast.Name) and x.value.id in ('self', 'cls')]
                            if l: h2 = f'{rel(f)}:{min(l)}'
                    if h2: break
                h = h2 or (h if h else 'outside' if not mine(getattr(sys.modules.get(k.__module__), '__file__', None)) else None)
        elif how == 'name' and h:
            # A name that is given a function or class stands for it, as well.
            x = first(mods[path], name)
            if x: a.add(x)
            a.update(either(mods[path], name))
        elif how == 'attr': a.update(declared(path, line, col, name))
        if h: a.add(h)
    # So is an attribute that holds a function.
    if how == 'attr' and call:
        for v, *base in vs:
            k = base[0] if isinstance(base[0], type) else type(base[0])
            if not isinstance(base[0], types.ModuleType): a.update('maybe=' + x for x in given(k, name) if x not in a)
    # What only another run would tell is not certain.
    if how == 'name' and not own and tried(path, name) or how == 'attr' and len({x for x in a if '=' not in x}) > 1 and untold(path, line, col, name): a.add('either')
    if a: put('call' if call else 'use', f'{path}:{line}:{col}', name, *a)

for path, t in trees.items():
    def go(n, inside):
        for c in ast.iter_child_nodes(n):
            if isinstance(c, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                put('def', f'{path}:{c.lineno}:{c.name}', c.name, 'class' if isinstance(c, ast.ClassDef) else 'function'); go(c, 'class' if isinstance(c, ast.ClassDef) else 'function'); continue
            if isinstance(c, ast.TypeAlias): put('def', f'{path}:{c.lineno}:{c.name.id}', c.name.id, 'type_alias'); continue
            if isinstance(c, ast.Name) and isinstance(c.ctx, ast.Store) and inside != 'function' and not isinstance(n, ast.AugAssign): put('def', f'{path}:{first_of(t, c, inside)}:{c.id}', c.id, 'field' if inside == 'class' else 'variable')
            if isinstance(c, ast.Attribute) and isinstance(c.ctx, ast.Store) and isinstance(c.value, ast.Name) and c.value.id == 'self': attrs.setdefault((id_of(t, c), c.attr), c.lineno)
            if isinstance(c, (ast.Lambda, ast.ListComp, ast.SetComp, ast.DictComp, ast.GeneratorExp)): continue
            go(c, inside)
    # Names that are not read when it runs: in imports and type hints, in
    # patterns, in `global`, and those that are given a value.
    lines = open(os.path.join(root, path)).read().split('\n')
    def name_at(l, c, name, soft=False):
        if any((f, f'{path}:{l}:{c}', name) in out for f in ('use', 'call')) or path not in mods: return
        x = first(mods[path], name); h = home(vars(mods[path]).get(name)) if name in vars(mods[path]) else None
        a = {y for y in (x, h) if y} | set(either(mods[path], name))
        if name in type_checked(path): a.add(type_checked(path)[name])
        if not a: a = {'outside'}
        if tried(path, name): a.add('either')
        put('use', f'{path}:{l}:{c}', name, *(('maybe=' + y if soft and y != 'outside' else y) for y in a))
    def hint(n, dl=0, dc=0):
        for c in ast.walk(n):
            if isinstance(c, ast.Name): name_at(c.lineno + dl, c.col_offset + dc, c.id)
            if isinstance(c, ast.Constant) and isinstance(c.value, str): hint(ast.parse(c.value, mode='eval'), c.lineno - 1, c.col_offset + 1)
    for n in ast.walk(t):
        if isinstance(n, ast.ImportFrom):
            for x in n.names:
                if x.name == '*' or path not in mods: continue
                q = importlib.util.resolve_name('.' * n.level + (n.module or ''), mods[path].__package__)
                m = sys.modules.get(q); k = f'{path}:{x.lineno}:{x.col_offset}'
                v = getattr(m, x.name, None); h = {y for y in (first(m, x.name) if m else None, home(v) if v is not None else None) if y and y != 'outside'}
                # A module may be left out: it is an import of the file.
                put('use', k, x.name, *(({'maybe=' + y for y in h} if isinstance(v, types.ModuleType) else h) or {'outside'}))
        for x in (getattr(n, 'annotation', None), getattr(n, 'returns', None)):
            if x: hint(x)
        if isinstance(n, ast.MatchClass): hint(n.cls)
        if isinstance(n, ast.Global):
            for x in n.names: name_at(n.lineno, len(lines[n.lineno - 1][:re.search(r'\b' + x + r'\b', lines[n.lineno - 1]).start()].encode()), x, True)
        if isinstance(n, ast.Name) and isinstance(n.ctx, ast.Store):
            own = is_local(path, n.lineno, n.col_offset, n.id)
            if own: put('use', f'{path}:{n.lineno}:{n.col_offset}', n.id, f'local={path}:{abs(own)}')
            else: name_at(n.lineno, n.col_offset, n.id, True)
        # What is in a function that never ran, by the scopes alone.
        if isinstance(n, ast.Name) and isinstance(n.ctx, ast.Load) and not n.id.startswith('__'):
            own = is_local(path, n.lineno, n.col_offset, n.id)
            if not own: name_at(n.lineno, n.col_offset, n.id)
            elif not any((f, f'{path}:{n.lineno}:{n.col_offset}', n.id) in out for f in ('use', 'call')): put('use', f'{path}:{n.lineno}:{n.col_offset}', n.id, f'local={path}:{abs(own)}')
        if isinstance(n, ast.arg): put('use', f'{path}:{n.lineno}:{n.col_offset}', n.arg, f'local={path}:{n.lineno}')
    attrs = {}
    def id_of(t, c): return next((k.name for k in ast.walk(t) if isinstance(k, ast.ClassDef) and k.lineno <= c.lineno <= k.end_lineno), '')
    def first_of(t, c, inside):
        k = id_of(t, c) if inside == 'class' else None
        return min([x.lineno for x in ast.walk(t) if isinstance(x, ast.Name) and isinstance(x.ctx, ast.Store) and x.id == c.id and (k is None and x.col_offset == c.col_offset or k and id_of(t, x) == k)] + [c.lineno])
    go(t, 'module')
    for (k, a), l in attrs.items(): put('def', f'{path}:{l}:{a}', a, 'field')
    # What gives such a part a value names it, too.
    for n in ast.walk(t):
        if isinstance(n, ast.Attribute) and isinstance(n.ctx, ast.Store) and isinstance(n.value, ast.Name) and n.value.id == 'self' and (id_of(t, n), n.attr) in attrs:
            put('use', f'{path}:{n.end_lineno}:{n.end_col_offset - len(n.attr.encode())}', n.attr, f"maybe={path}:{attrs[id_of(t, n), n.attr]}")
        elif isinstance(n, ast.Attribute) and isinstance(n.ctx, ast.Store) and any(k[1] == n.attr for k in attrs):
            put('use', f'{path}:{n.end_lineno}:{n.end_col_offset - len(n.attr.encode())}', n.attr, *(f'maybe={path}:{l}' for k, l in attrs.items() if k[1] == n.attr))
    m = mods.get(path); pack = m.__package__ if m else ''
    for n in ast.walk(t):
        if isinstance(n, ast.Call) and ast.unparse(n.func) == 'importlib.import_module' and isinstance(n.args[0], ast.Constant): f = getattr(sys.modules.get(n.args[0].value), '__file__', None); put('import', f'{path}:{n.lineno}', '-', rel(f) if mine(f) else 'outside')
        if isinstance(n, ast.Import):
            for a in n.names: f = getattr(sys.modules.get(a.name), '__file__', None); put('import', f'{path}:{n.lineno}', '-', rel(f) if mine(f) else 'outside')
        if isinstance(n, ast.ImportFrom):
            q = importlib.util.resolve_name('.' * n.level + (n.module or ''), pack)
            for a in n.names:
                x = sys.modules.get(f'{q}.{a.name}') if a.name != '*' and isinstance(getattr(sys.modules.get(q), a.name, None), types.ModuleType) else sys.modules.get(q)
                f = getattr(x, '__file__', None); put('import', f'{path}:{n.lineno}', '-', rel(f) if mine(f) else 'outside')
                # The package of a module is run before it.
                f = getattr(sys.modules.get(q), '__file__', None)
                if x is not sys.modules.get(q) and mine(f): put('import', f'{path}:{n.lineno}', '-', rel(f))
# A method, and those of the classes below that take its place.
for m in mods.values():
    for c in list(vars(m).values()):
        if not isinstance(c, type) or c.__module__ != m.__name__: continue
        below = list(c.__subclasses__())
        for b in below: below.extend(x for x in b.__subclasses__() if x not in below)
        for n, f in vars(c).items():
            if not isinstance(f, types.FunctionType) or n.startswith('__'): continue
            r = [home(vars(b)[n]) for b in below if n in vars(b) and isinstance(vars(b)[n], types.FunctionType)]
            if any(r): put('runs', home(f), n, *[x for x in r if x])
# What a package with a `__all__` in each module offers.
if os.path.exists(os.path.join(root, case, 'pyproject.toml')):
    here = os.path.join(root, case)
    for d in sorted(os.listdir(here)):
        if not os.path.exists(os.path.join(here, d, '__init__.py')): continue
        r = subprocess.run([sys.executable, '-B', os.path.join(os.path.dirname(os.path.realpath(__file__)), '../../evals/references/truth_surface_names.py'), here, d], capture_output=True, text=True, check=True)
        for l in r.stdout.split('\n'):
            if l: p, l, n = l.split('\t'); put('public', f'{case}/{p}:{l}:{n}', n, 'yes')
        put('offers', case, '-', 'top')
# The definitions around each name, for facts `in`.
for (f, p, n) in list(out):
    if f not in ('use', 'call', 'def'): continue
    path, l, c = p.split(':'); l = int(l); a = set(); last = None
    for k in ast.walk(trees[path]):
        if not isinstance(k, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)) or f == 'def' and k.lineno == l and k.name == n: continue
        fn = not isinstance(k, ast.ClassDef); col = 0 if f == 'def' else int(c)
        # What a function's decorators and defaults use is run outside of it.
        if fn and k.body[0].lineno == k.lineno: inside = l == k.lineno and (f == 'def' and k.name != n or col >= k.body[0].col_offset)
        else: inside = (k.body[0].lineno if fn else k.lineno) <= l <= k.end_lineno
        if inside: a.add(('fn=' if fn else '') + f'{path}:{k.lineno}'); last = k if last is None or k.lineno >= last.lineno else last
    if f == 'def' and isinstance(last, ast.ClassDef): a.add('member')
    put('in', p, n, *a)
for (f, p, n), a in sorted(out.items()): print(case, f, p, n, ' '.join(sorted(x for x in a if x)), sep='\t')
