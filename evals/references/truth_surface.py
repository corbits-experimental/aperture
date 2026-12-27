"""What rustdoc says a crate makes public: truth_surface.py FOLDER JSON...
Prints `file<TAB>line<TAB>name`, the file as seen from FOLDER, for each item
that is written there, but for modules and what `derive` makes. The JSON is what `rustdoc -Zunstable-options
--output-format json --document-hidden-items` writes."""
import json, sys, os
root = os.path.realpath(sys.argv[1]); out = set()
for path in sys.argv[2:]:
    d = json.load(open(path)); ix = d['index']; seen = set(); later = []
    def say(i):
        s = i.get('span')
        if not s or not i.get('name'): return
        f = os.path.realpath(os.path.join(root, s['filename']))
        if f.startswith(root + '/'): out.add((f[len(root) + 1:], s['begin'][0], i['name']))
    def walk(id):
        i = ix.get(str(id))
        # Documents may list what is private, too.
        if not i or id in seen or i.get('visibility') not in ('public', 'default'): return
        seen.add(id)
        kind, v = next(iter(i['inner'].items())) if isinstance(i['inner'], dict) else (i['inner'], {})
        if kind == 'module':
            for x in v['items']: walk(x)
        elif kind == 'use':
            t = ix.get(str(v['id'])) if v['id'] is not None else None
            if not t: return
            if v['is_glob']:
                k, w = next(iter(t['inner'].items()))
                for x in (w.get('items') or w.get('variants') or []): walk(x)
            else: walk(v['id'])
        elif kind == 'impl':
            if v['is_synthetic'] or v['blanket_impl']: return
            if 'automatically_derived' in str(i.get('attrs')): return
            # What a trait asks for is seen where the trait is.
            t = v.get('trait')
            if t and str(t['id']) in ix and t['id'] not in seen and ix[str(t['id'])]['crate_id'] == i['crate_id']: later.append((t['id'], v['items'])); return
            for x in v['items']: walk(x)
        else:
            say(i)
            if not isinstance(v, dict): return
            k = v.get('kind')
            if kind == 'struct':
                p = k.get('plain') if isinstance(k, dict) else None
                for x in (p['fields'] if p else []): walk(x)
            if kind == 'union':
                for x in v['fields']: walk(x)
            if kind == 'variant' and isinstance(k, dict) and 'struct' in k:
                for x in k['struct']['fields']: walk(x)
            for f in ('variants', 'impls', 'items'):
                for x in v.get(f) or []: walk(x)
    walk(d['root'])
    while ready := [x for x in later if x[0] in seen]:
        later = [x for x in later if x[0] not in seen]
        for _, items in ready:
            for x in items: walk(x)
for r in sorted(out): print(*r, sep='\t')
