"""What the Rust compiler says about the cases: rust.py PROJECT, a workspace
of which every folder is a case.

Three questions: the links that rustdoc makes from each name to what it means;
the items that rustdoc lists; and, as those links leave out fields and what is
in a macro, what rustc no longer finds when a definition is called something
else. That last is asked of one definition of every case at a time."""
import concurrent.futures, json, os, re, subprocess, sys, collections
root = os.path.realpath(sys.argv[1]); here = os.path.dirname(os.path.realpath(__file__))
env = os.environ | {'CARGO_TARGET_DIR': root + '-target', 'RUSTC_BOOTSTRAP': '1', 'CARGO_NET_OFFLINE': 'true', 'CARGO_TERM_COLOR': 'never'}
flags = '-Zunstable-options --document-private-items --document-hidden-items -Awarnings '
def cargo(*a, **more):
    return subprocess.run(['cargo', *a], cwd=root, env=env | more, capture_output=True, text=True)
def must(p):
    if p.returncode: sys.exit(p.stderr[-6000:])
    return p
meta = json.loads(must(cargo('metadata', '--no-deps', '--format-version', '1')).stdout)
# Crate name to the folder that its files are named from.
crates = {t['name'].replace('-', '_'): os.path.relpath(os.path.dirname(t['src_path']), root) for p in meta['packages'] for t in p['targets'] if set(t['kind']) & {'lib', 'bin', 'proc-macro'}}
# Once as it is, and once with what `#[cfg(special)]` lets in.
docs = [root + '-target', root + '-special']
def document(dir, more):
    # In this order: what lists the items takes the pages away.
    for x in ('--output-format json', '--generate-link-to-definition'): must(cargo('doc', '--workspace', '--no-deps', CARGO_TARGET_DIR=dir, RUSTDOCFLAGS=flags + more + x))
with concurrent.futures.ThreadPoolExecutor() as pool: list(pool.map(document, docs, ['', '--cfg special ']))
out = collections.defaultdict(set)
def put(facet, place, name, *answers): out[place.split('/')[0], facet, place, name].update(answers)
source = {}
def text(p):
    if p not in source: source[p] = open(os.path.join(root, p)).read().split('\n')
    return source[p]
def called(p, l, c):
    m = re.compile(r'(?:r#)?(\w+)').match(text(p)[l - 1].encode()[c:].decode()); return m[1] if m else '?'

links = []
for d in docs:
    r = subprocess.run([sys.executable, here + '/../../evals/references/truth_rustdoc.py', d + '/doc'] + [f'{k}={v}' for k, v in crates.items()], env=env | {'LOCALS': '1'}, capture_output=True, text=True)
    if r.returncode: sys.exit(r.stderr)
    links += [(d, l) for l in r.stdout.split('\n')]
builds = collections.defaultdict(lambda: collections.defaultdict(set))
for d, l in links:
    if not l: continue
    p, n, c, kind, q, m = l.split('\t')
    name = called(p, int(n), int(c))
    if name in ('self', 'Self', 'super', 'crate'): continue
    c = int(c)
    if text(p)[int(n) - 1].encode()[c - 2:c] == b'r#': c -= 2; kind = 'call' if kind == 'local' and re.search(r'\bfn r#' + name, text(q)[int(m) - 1]) else kind
    facet = 'call' if kind in ('call', 'method') else 'use'; builds[facet, f'{p}:{n}:{c}', name][d].add(q)
    put(facet, f'{p}:{n}:{c}', name, 'outside' if q == '-' else ('local=' if kind == 'local' else '') + f'{q}:{m}')
# Outside in one build and here in the other: neither is certain.
for k, v in builds.items():
    if len(v) == 2 and sorted(x == {'-'} for x in v.values()) == [False, True]: put(*k, 'either')

family = dict(function='function', struct='class', union='class', enum='enum', variant='enum_member', trait='interface', type_alias='type_alias', constant='variable', static='variable', struct_field='field', macro='macro', module='module', assoc_type='type_alias', assoc_const='variable', proc_macro='function')
defs = []   # file, line, byte column of the name, name, may be renamed
impls = {}   # (type, trait, method) to where that is written
for doc, crate in [(d + '/doc', c) for d in docs for c in crates]:
    f = f'{doc}/{crate}.json'
    if not os.path.exists(f): continue
    d = json.load(open(f)); ix = d['index']; base = crates[crate]
    def spot(i):
        """File, line and column of the name of an item."""
        s = i.get('span')
        if not s or not i.get('name'): return None
        p = os.path.relpath(os.path.realpath(os.path.join(root, s['filename'])), root)
        if p.startswith('..'): return None
        for n in range(s['begin'][0], min(s['end'][0], len(text(p))) + 1):
            line = text(p)[n - 1]; at = s['begin'][1] - 1 if n == s['begin'][0] else 0
            kw = {'function': r'\bfn\s+', 'struct': r'\bstruct\s+', 'enum': r'\benum\s+', 'trait': r'\btrait\s+', 'module': r'\bmod\s+', 'macro': r'\bmacro_rules!\s*', 'constant': r'\bconst\s+', 'assoc_const': r'\bconst\s+', 'static': r'\bstatic\s+(?:mut\s+)?', 'type_alias': r'\btype\s+', 'assoc_type': r'\btype\s+', 'union': r'\bunion\s+'}.get(next(iter(i['inner'])), r'\b')
            m = re.compile(kw + r'((?:r#)?' + re.escape(i['name']) + r')(?!\w)').search(line, max(at, 0))
            if m: return p, n, len(line[:m.start(1)].encode())
        return None
    implied = {}
    for i in ix.values():
        kind = next(iter(i['inner'])) if isinstance(i['inner'], dict) else i['inner']
        if kind == 'impl':
            v = i['inner']['impl']
            if v.get('trait') and not v['is_synthetic'] and not v['blanket_impl']:
                for x in v['items']:
                    implied[x] = v['trait']['id']
                    if spot(ix[str(x)]) and (v['for'].get('resolved_path') or v['for'].get('primitive')): impls[crates[crate].split('/')[0], (v['for'].get('resolved_path') or {'path': v['for'].get('primitive')})['path'], v['trait']['path'].split('::')[-1], ix[str(x)]['name']] = '%s:%d' % spot(ix[str(x)])[:2]
    derived = {x for i in ix.values() if 'impl' in i['inner'] and 'automatically_derived' in str(i.get('attrs')) for x in i['inner']['impl']['items']}
    for k, i in ix.items():
        kind = next(iter(i['inner'])) if isinstance(i['inner'], dict) else i['inner']
        if kind not in family or i['id'] in derived or i['crate_id'] != 0: continue
        at = spot(i)
        if not at or kind == 'struct_field' and i['name'].isdigit(): continue
        # What a macro makes stands where the macro is used.
        p, n, c = at
        if called(p, n, c) != i['name']: continue
        put('def', f'{p}:{n}:{i["name"]}', i['name'], family[kind])
        if kind != 'macro' and any(i['id'] in m['inner']['module']['items'] for m in ix.values() if 'module' in m['inner']):
            # Of what is private rustdoc only says up to where it can be seen.
            wide = i['visibility'] == 'public' or re.search(r'\bpub(\([^)]*\))?\s+(\w+\s+)*$', text(p)[n - 1].encode()[:c].decode())
            put('export', f'{p}:{n}:{i["name"]}', i['name'], 'yes' if wide else 'no')
        if i['id'] not in implied: defs.append((base.split('/')[0], p, n, c, i['name']))
        else:
            t = ix.get(str(implied[i['id']]))
            if t: 
                for x in t['inner']['trait']['items']:
                    o = ix.get(str(x))
                    if o and o['name'] == i['name'] and 'function' in o['inner'] and spot(o): q, m, _ = spot(o); put('runs', f'{q}:{m}', i['name'], f'{p}:{n}')

# Functions in functions and in tests are not in what rustdoc lists.
for p in [os.path.relpath(os.path.join(d, f), root) for d, _, fs in os.walk(root) for f in fs if f.endswith('.rs')]:
    for n, l in enumerate(text(p)):
        for m in re.finditer(r'\b(fn|mod|struct|enum|trait)\s+((?:r#)?\w+)\s*[(<{;]', re.sub(r'//.*', '', l)):
            name = m[2].removeprefix('r#')
            put('def', f'{p}:{n + 1}:{name}', name, dict(fn='function', mod='module', struct='class', enum='enum', trait='interface')[m[1]])
# `mod a;` leads to a file.
for p in [os.path.relpath(os.path.join(d, f), root) for d, _, fs in os.walk(root) for f in fs if f.endswith('.rs')]:
    for n, l in enumerate(text(p)):
        m = re.match(r'\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;', l)
        if not m: continue
        put('def', f'{p}:{n + 1}:{m[1]}', m[1], 'module')
        for q in crates:
            j = f'{docs[0]}/doc/{q}.json'
            if not p.startswith(crates[q] + '/') or not os.path.exists(j): continue
            for i in json.load(open(j))['index'].values():
                if 'module' in i['inner'] and i['name'] == m[1]:
                    f = os.path.relpath(os.path.realpath(os.path.join(root, i['span']['filename'])), root)
                    if f != p: put('import', f'{p}:{n + 1}', m[1], f)

by = collections.defaultdict(list)
for c, *x in sorted(set(defs)): by[c].append(x)
codes = {'E0609', 'E0610', 'E0560', 'E0559', 'E0026', 'E0599', 'E0425', 'E0412', 'E0433', 'E0432', 'E0405', 'E0404', 'E0574', 'E0531', 'E0532', 'E0423', 'E0576', 'E0615', 'E0616', 'E0422', 'E0220', 'E0407', None}
for k in range(max(map(len, by.values()), default=0)):
    changed = {}
    for c, v in by.items():
        if k < len(v): changed[c] = v[k]
    was = {}
    for p, n, c, name in changed.values():
        whole = '\n'.join(text(p)); was[p] = whole
        l = list(text(p)); b = l[n - 1].encode(); l[n - 1] = (b[:c] + b'zzz' + b[c:]).decode() if not b[c:].startswith(b'r#') else l[n - 1]
        open(os.path.join(root, p), 'w').write('\n'.join(l))
    for l in cargo('check', '--workspace', '--keep-going', '--all-targets', '--message-format=json', RUSTFLAGS='-Awarnings').stdout.split('\n'):
        if not l.startswith('{'): continue
        m = json.loads(l).get('message')
        if not isinstance(m, dict) or m.get('level') != 'error' or ((m.get('code') or {}).get('code')) not in codes: continue
        for s in m['spans']:
            while s and not (s['is_primary'] and s['file_name'] in source): s = (s.get('expansion') or {}).get('span'); s = s and s | {'is_primary': True}
            if not s: continue
            p = s['file_name']; mine = changed.get(p.split('/')[0])
            if not mine or s['line_start'] != s['line_end']: continue
            q, n, c, name = mine
            line = text(p)[s['line_start'] - 1]; a = s['column_start'] - 1; z = s['column_end'] - 1
            if p == q and s['line_start'] == n and a > len(line.encode()[:c].decode()): a -= 3; z -= 3
            part = line[a:z]
            # The name in what is pointed at: `a::name`, or `{name}` in a text.
            hit = re.search(r'(?:^|\W)(?:r#)?(' + re.escape(name) + r')(?=\W|$)', part)
            if not hit: continue
            col = len(line[:a + hit.start(1)].encode()); code = (m.get('code') or {}).get('code')
            if code == 'E0407' or (p, s['line_start'], col) == (q, n, c) or re.search(r'\bfn\s+$', line[:a + hit.start(1)]): continue
            place = f'{p}:{s["line_start"]}:{col}'; after = line[a + hit.end(1):].lstrip()
            f = 'call' if re.match(r'(::<[^()]*>)?\(', after) or after.startswith('!(') else 'use'
            if not any((place.split('/')[0], g, place, name) in out for g in ('use', 'call')): put(f, place, name, f'{q}:{n}')
    for p, w in was.items(): open(os.path.join(root, p), 'w').write(w)
# What a tuple struct or variant is made with is no function to those who ask.
kinds = {}
for (c, f, p, n), a in out.items():
    if f == 'def': kinds[p.rsplit(':', 1)[0], n] = a
for k in [k for k in out if k[1] == 'call' and any(kinds.get((a, k[3]), set()) & {'enum_member', 'class'} for a in out[k])]: out[k[0], 'use', k[2], k[3]] |= out.pop(k)
# `use` leads to files: those of the modules on its way, or of what it names.
for (c, f, p, n), a in list(out.items()):
    file, l = p.split(':')[:2]
    if f != 'use' or not re.search(r'\buse\s+[^;]*$', text(file)[int(l) - 1].encode()[:int(p.split(':')[2])].decode()): continue
    for x in a:
        if x in ('outside', 'either'): continue
        q, m = x.split(':'); put('import', f'{file}:{l}', '-', 'maybe=' + q, *['maybe=' + y for y in out.get((c, 'import', x, n), ())])
# Which implementation of a trait a call is of is in what is compiled.
def compiled(c):
    f = f'{root}/{c}/src/lib.rs'
    if os.path.exists(f'{root}/{c}/lib') or not os.path.exists(f) or ' for ' not in open(f).read(): return ''
    return must(subprocess.run(['rustc', '--edition', '2024', '--crate-type', 'lib', '--crate-name', 'x', '-Awarnings', '-Zunpretty=mir', '-Zmir-include-spans=yes', f'{c}/src/lib.rs'], cwd=root, env=env, capture_output=True, text=True)).stdout
with concurrent.futures.ThreadPoolExecutor() as pool: mir = list(pool.map(compiled, sorted(by)))
for l in '\n'.join(mir).split('\n'):
    m = re.search(r'<(&?[\w:]+) as ([\w:]+)(?:<(.*?)>)?>::(\w+)\(.* at ([^ :]+):(\d+):\d+', l)
    if not m: continue
    t, trait, of, name = m[1].split('::')[-1], m[2].split('::')[-1], m[3], m[4]
    # `x.into()` runs the `from` of the type that is wanted.
    c = m[5].split('/')[0]
    to = impls.get((c, of, 'From', 'from')) if (trait, name) == ('Into', 'into') else impls.get((c, t, trait, name))
    for k in out:
        if to and k[1] == 'call' and k[3] == name and k[2].startswith(f'{m[5]}:{m[6]}:'): out[k].add(to)
# `let f = g;`: `f` stands for that function.
for (c, f, p, n), a in list(out.items()):
    if not any(x.startswith('local=') for x in a): continue
    file, l = next(iter(x for x in a if x.startswith('local=')))[6:].split(':')
    m = re.search(r'\blet\s+' + n + r'\s*(?::[^=]+)?=\s*([\w:]+)\s*;', text(file)[int(l) - 1])
    if m:
        for k, b in list(out.items()):
            if k[1] == 'use' and k[3] == m[1].split('::')[-1] and k[2].startswith(f'{file}:{l}:'): a |= b
# Every other name: new variables, and modules on the way to something.
told = {k[2] for k in out if k[1] in ('use', 'call')}
where = collections.defaultdict(set)
for (c, f, p, n), a in list(out.items()):
    if f == 'def' and 'module' in a:
        q, l, _ = p.rsplit(':', 2); where[c, n].add(f'{q}:{l}')
        for g, x in list(out.items()):
            if g[1] == 'import' and g[2] == f'{q}:{l}': where[c, n] |= {y + ':1' for y in x if ':' not in y and '=' not in y}
        for d in (os.path.dirname(q), os.path.splitext(q)[0]):
            for x in (f'{d}/{n}.rs', f'{d}/{n}/mod.rs'):
                if os.path.exists(os.path.join(root, x)): where[c, n].add(x + ':1')
# A module is where it is declared and the file that this leads to, and one of
# several if builds differ.
for (c, f, p, n), a in list(out.items()):
    if f != 'use' or not a & where[c, n]: continue
    a |= {'maybe=' + x for x in where[c, n] - a if x.endswith(':1') and x[:-2] not in {y.rsplit(':', 1)[0] for y in a} or '#[cfg(' in text(x.rsplit(':', 1)[0])[max(int(x.rsplit(':', 1)[1]) - 2, 0)]}
for p in [os.path.relpath(os.path.join(d, f), root) for d, _, fs in os.walk(root) for f in fs if f.endswith('.rs')]:
    c = p.split('/')[0]
    for i, l in enumerate(text(p)):
        l = re.sub(r'//.*', '', l)
        for m in re.finditer(r'\blet\s+(?:mut\s+)?(\w+)|[(,|]\s*(?:mut\s+)?(\w+)\s*:(?!:)|(?<![\w\'])(\w+)(?=::)|(\'\w+)', l):
            g = m.lastindex; n = m[g]; k = f'{p}:{i + 1}:{len(l[:m.start(g)].encode())}'
            if g == 3 and l[m.end(g):].startswith('::*') and re.search(r'\buse\b', l):
                # All of something: it may be said of the whole statement.
                u = re.search(r'(pub(\([^)]*\))?\s+)?use\b', l); some = {x[2].rsplit(':', 1)[0] for x in out if x[0] == c and x[1] == 'def' and x[3] == n} | where[c, n]
                put('use', f'{p}:{i + 1}:{len(l[:u.start()].encode())}', '*', *('maybe=' + x for x in some))
            if k in told or (c, 'def', f'{p}:{i + 1}:{n}', n) in out or n in ('self', 'Self', 'super', 'crate') or not l[:m.start(g)].count('"') % 2 == 0: continue
            if g == 3: put('use', k, n, *(['maybe=' + x for x in where[c, n]] or ['outside']))
            elif g == 4: put('use', f'{p}:{i + 1}:{len(l[:m.start(g) + 1].encode())}', n[1:], 'outside')
            else: put('use', k, n, f'local={p}:{i + 1}')
# What each crate makes public, by what rustdoc can reach from its root.
for q in crates:
    j = f'{docs[0]}/doc/{q}.json'
    if not os.path.exists(j) or not os.path.exists(os.path.join(root, crates[q], 'lib.rs')): continue
    c = crates[q].split('/')[0]
    r = subprocess.run([sys.executable, here + '/../../evals/references/truth_surface.py', root, j], capture_output=True, text=True, check=True)
    for l in r.stdout.split('\n'):
        if not l: continue
        p, l, n = l.split('\t')
        if p.split('/')[0] != c: continue
        at = min((int(k[2].rsplit(':', 2)[1]) for k in out if k[1] == 'def' and k[3] == n and k[2].startswith(p + ':') and int(k[2].rsplit(':', 2)[1]) >= int(l)), default=None)
        if at: put('public', f'{p}:{at}:{n}', n, 'yes')
    if crates[q] == c + '/src': put('offers', c, '-', 'all')
# The items around each name, for facts `in`, by the braces.
def items(p):
    t = re.sub(r'//[^\n]*|"(?:[^"\\\n]|\\.)*"|\'(?:[^\'\\]|\\.)\'', lambda m: ' ' * len(m[0]), '\n'.join(text(p)))
    got = []
    for m in re.finditer(r'\b(fn|struct|enum|union|trait|impl|type|macro_rules!)(?!\w)\s*(?:<[^{;]*?>\s*)?((?:r#)?\w+)', t):
        if m[1] == 'impl' and not re.search(r'(^|[;{}\]])\s*(unsafe\s+)?$', t[:m.start()]): continue
        i = m.end(); d = 0
        while i < len(t):
            if t[i] in '{([': d += 1
            if t[i] in '})]':
                d -= 1
                if d == 0 and t[i] == '}' or d < 0: break
            if t[i] == ';' and d == 0: break
            i += 1
        got.append((m[1], m.start(2), i, t.count('\n', 0, m.start(2)) + 1, m[2].removeprefix('r#')))
    return got, t
known = {}
for (c, f, p, n) in list(out):
    if f not in ('use', 'call', 'def'): continue
    path, l, col = p.split(':'); l = int(l)
    if path not in known: known[path] = items(path)
    its, t = known[path]
    begin = sum(len(x) + 1 for x in text(path)[:l - 1]); line = text(path)[l - 1]
    if f == 'def': at = begin + (re.search(r'\b' + re.escape(n) + r'\b', line) or re.search('', line)).start()
    else: at = begin + len(line.encode()[:int(col)].decode())
    v = [x for x in its if x[1] <= at < x[2] and not (f == 'def' and x[3] == l and x[4] == n and x[0] != 'impl')]
    a = {('fn=' if x[0] in ('fn', 'macro_rules!') else '') + f'{path}:{x[3]}' for x in v if x[0] != 'impl'}
    if f == 'def' and v and max(v, key=lambda x: x[1])[0] not in ('fn', 'macro_rules!'): a.add('member')
    # What a type is by itself, `impl Show for Cup`, does not use it: rustc says
    # of such a type that it is never constructed.
    if f != 'def' and any(x[0] == 'impl' and '{' not in t[x[1]:at] and not re.match(r'[^{]*\bfor\b', t[at:x[2]]) and '<' not in t[t.rfind(' for ', 0, at) if ' for ' in t[x[1]:at] else x[1]:at] for x in its if x[1] <= at < x[2]): a |= {x for x in out[c, f, p, n] if '=' not in x}
    if f == 'def' and l > 1 and re.search(r'#\[(\w+::)?test\]', text(path)[l - 2] + line): a.add('member')   # run by the test runner
    out[c, 'in', p, n] |= a
for (c, f, p, n), a in sorted(out.items()): print(c, f, p, n, ' '.join(sorted(a)), sep='\t')
