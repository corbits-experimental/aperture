"""What ran: truth_run.py ROOT TEST_MODULE... runs the tests against the
modules in ROOT and prints each call that was made there with the function that
ran, as truth.go does. A call that ran several has several lines."""
import sys, os, types, dis
root = os.path.realpath(sys.argv[1]); sys.path.insert(0, root)
mon = sys.monitoring; T = 4; mon.use_tool_id(T, 'truth'); seen = {}; where = {}; often = {}
def target(f):
    f = getattr(f, '__func__', f)
    f = getattr(f, '__wrapped__', f) if not isinstance(f, (types.FunctionType, type)) else f
    if isinstance(f, types.FunctionType): return f.__code__.co_filename, f.__code__.co_firstlineno, f.__name__
    if isinstance(f, type):
        m = sys.modules.get(f.__module__); p = getattr(m, '__file__', None) or ''
        return p, getattr(f, '__firstlineno__', 0), f.__name__
    return '', 0, ''
def call(code, off, f, arg0):
    p = where.get(code.co_filename)
    if p is None: r = os.path.realpath(code.co_filename); p = where[code.co_filename] = r[len(root) + 1:] if r.startswith(root + os.sep) else ''
    if not p: return mon.DISABLE
    try: t = target(f)
    except Exception: return
    seen.setdefault((code, off), set()).add(t)
    # A call in a loop has shown what it does after some rounds.
    n = often[code, off] = often.get((code, off), 0) + 1
    if n > 300: return mon.DISABLE
mon.register_callback(T, mon.events.CALL, call); mon.set_events(T, mon.events.CALL)
import unittest, io
for m in sys.argv[2:]:
    try:
        s = unittest.defaultTestLoader.loadTestsFromName('test.' + m)
        unittest.TextTestRunner(stream=io.StringIO(), verbosity=0).run(s)
    except BaseException as e: print(m, type(e).__name__, e, file=sys.stderr)
mon.set_events(T, 0)
import ast
trees = {}
def calls(path):
    if path not in trees:
        try: src = open(path, 'rb').read(); trees[path] = {(n.lineno, n.col_offset, n.end_lineno, n.end_col_offset): n for n in ast.walk(ast.parse(src)) if isinstance(n, ast.Call)}, src.split(b'\n')
        except Exception: trees[path] = {}, []
    return trees[path]
def line(p, n, name):
    # The first line is that of a decorator, if there is one.
    _, l = calls(p)
    for i in range(n - 1, min(n + 30, len(l))):
        s = l[i].strip()
        if s.startswith((b'def ', b'async def ', b'class ')) and name.encode() in s: return i + 1
    return n
out = set()
for (code, off), ts in seen.items():
    pos = list(code.co_positions())[off // 2]; tree, lines = calls(code.co_filename)
    if None in pos: continue
    n = tree.get((pos[0], pos[2], pos[1], pos[3]))
    if n is None: continue
    if isinstance(n.func, ast.Attribute): kind, l, c = 'method', n.func.end_lineno, n.func.end_col_offset - len(n.func.attr.encode())
    elif isinstance(n.func, ast.Name): kind, l, c = 'call', n.func.lineno, n.func.col_offset
    else: continue
    for p, dl, name in ts:
        r = os.path.realpath(p) if p else ''
        ok = r.startswith(root + os.sep) and dl
        out.add((where[code.co_filename], l, c, kind, r[len(root) + 1:] if ok else '-', line(p, dl, name) if ok else 0))
for o in sorted(out): print(*o, sep='\t')
