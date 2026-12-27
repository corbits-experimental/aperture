"""What the Rust compiler links each name to, from the source pages that
`rustdoc -Zunstable-options --generate-link-to-definition` writes:
truth_rustdoc.py DOC CRATE=FOLDER... where FOLDER is where that crate's `src`
is in the project. Prints the same as truth.go. Fields have no links there."""
import sys, os, re, html, functools, bisect

doc, crates = sys.argv[1], dict(a.split('=', 1) for a in sys.argv[2:])
tag = re.compile(r'<a ([^>]*)>|</a>|<[^>]*>|[^<]+')

@functools.cache
def page(p):
    try: return open(p, encoding='utf8').read()
    except OSError: return ''

def place(path, line):
    """A source page as a file of the project."""
    r = os.path.relpath(path, os.path.join(doc, 'src')).split(os.sep)
    if r[0] not in crates: return ('-', 0)
    return (os.path.normpath('/'.join([crates[r[0]]] + r[1:]).removesuffix('.html')), int(line))

@functools.cache
def written(path):
    """The lines of a file of the project, from its source page."""
    for c, f in crates.items():
        if path.startswith(f + '/'):
            s = page(os.path.join(doc, 'src', c, path[len(f) + 1:] + '.html'))
            s = s[s.find('<code>', s.find('class="rust"')) + 6:s.rfind('</code></pre>')]
            return html.unescape(re.sub(r'<a [^>]*data-nosnippet>\d+</a>|<[^>]*>', '', s)).split('\n')
    return []

@functools.cache
def leads(base, href):
    if href.startswith('http'): return ('-', 0)
    path, _, frag = href.partition('#')
    path = os.path.normpath(os.path.join(os.path.dirname(base), path)) if path else base
    if os.sep + 'src' + os.sep in path[len(doc):]: return place(path, re.split(r'\D', frag)[0] or 1)
    s = page(path)
    if not s or path.endswith('index.html'): return None
    if frag.startswith('variant.'):
        # The page of an enum has no source links for its variants.
        whole, name = leads(base, href.split('#')[0]), frag.split('.')[1]
        lines = written(whole[0]) if whole else []
        return next(((whole[0], n + 1) for n in range(whole[1] - 1, len(lines)) if re.search(rf'(^|[{{,(\]]|\s){name}\b', lines[n].split('//')[0])), None) if lines else whole
    i = s.find(f'id="{frag}"') if frag else 0
    if i < 0: return None
    m = re.compile(r'<a class="src[^>]*href="([^"#]*)#(\d+)').search(s, i)
    return place(os.path.normpath(os.path.join(os.path.dirname(path), m[1])), m[2]) if m else None

for crate in crates:
    for d, _, fs in os.walk(os.path.join(doc, 'src', crate)):
        for f in fs:
            p = os.path.join(d, f); s = page(p)
            i = s.find('<code>', s.find('class="rust"'))
            if i < 0: continue
            text, links, begun, n, skip = [], [], None, 0, False
            for m in tag.finditer(s, i, s.index('</code></pre>', i)):
                t = m[0]
                if m[1] is not None:
                    skip = 'data-nosnippet' in m[1]
                    h = re.search(r'href="([^"]*)"', m[1])
                    begun = (h[1], n) if h and not skip else None
                elif t == '</a>':
                    if begun: links.append((*begun, n))
                    begun, skip = None, False
                elif t[0] != '<' and not skip:
                    t = html.unescape(t); text.append(t); n += len(t)
            text = ''.join(text)
            starts = [0] + [m.end() for m in re.finditer('\n', text)]
            me = place(p, 1)[0]
            for href, a, b in links:
                to, name = leads(p, href), re.search(r'[A-Za-z_]\w*$', text[a:b])
                if to is None or not name or '/index.html' in href: continue
                at = a + name.start(); l = bisect.bisect_right(starts, at) - 1
                before, after = text[max(0, at - 200):at], text[b:b + 200].lstrip()
                if re.search(r'(\b(fn|struct|enum|trait|mod|type|const|static|union)|\bmacro_rules!)\s+(r#)?$', before) and (to[0] == me or re.search(r'\bmod\s+$', before)): continue
                member, call = before.rstrip().endswith('.') and not before.rstrip().endswith('..'), bool(re.match(r'(::<[^()]*>)?\(', after))
                # Variables and parameters are linked too, but are no definitions.
                if to[0] == me and not member and not name[0][0].isupper():
                    line = text[starts[to[1] - 1]:].split('\n', 1)[0]
                    if not re.search(r'\b(fn|struct|enum|trait|mod|type|const|static|union|macro_rules!)\s+' + name[0] + r'\b', line):
                        if os.environ.get('LOCALS'): print(me, l + 1, len(text[starts[l]:at].encode()), 'local', *to, sep='\t')
                        continue
                kind = 'method' if member and call else 'field' if member else 'call' if call else 'name'
                print(me, l + 1, len(text[starts[l]:at].encode()), kind, *to, sep='\t')
