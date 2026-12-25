"""What a Python package says it offers: truth_surface_names.py FOLDER PACKAGE.
Imports each public module that has `__all__` and prints what truth_surface.py
does for each function and class named there that is written in FOLDER."""
import sys, os, importlib, pkgutil, inspect, warnings
warnings.simplefilter('ignore'); root = os.path.realpath(sys.argv[1]); sys.path.insert(0, root); out = set(); mods = []
top = importlib.import_module(sys.argv[2]); mods.append(top)
for m in pkgutil.walk_packages(top.__path__, top.__name__ + '.', onerror=lambda n: None):
    if any(p.startswith('_') for p in m.name.split('.')): continue
    try: mods.append(importlib.import_module(m.name))
    except BaseException: pass
for m in mods:
    for n in getattr(m, '__all__', ()):
        x = getattr(m, n, None); x = inspect.unwrap(x) if callable(x) and not inspect.isclass(x) else x
        if not (inspect.isfunction(x) or inspect.isclass(x)): continue
        try: f, line = os.path.realpath(inspect.getsourcefile(x)), inspect.getsourcelines(x)[1]
        except Exception: continue
        if f.startswith(root + os.sep): out.add((f[len(root) + 1:], line, x.__name__))
for r in sorted(out): print(*r, sep='\t')
