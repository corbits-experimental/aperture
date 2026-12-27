"""overlap.py: fails if an example of the skill or the language page gives away
a question of the sets here, by its form or by its code. It names the example
and the set and not the question, so that the held-out ones stay unread."""
import glob, os, re, sys
here = os.path.dirname(os.path.abspath(__file__)); root = here + '/../..'
one = lambda s: re.sub(r'\s+', ' ', s).strip()
def shape(q):
    """The query without what belongs to a project, and without its presentation."""
    q = re.sub(r'\d+', 'N', re.sub(r'"[^"]*"', 'T', re.sub(r'`[^`]*`', 'C', one(q))))
    q = re.split(r' (?:show|sort by|limit) ', q)[0]
    names = {}
    for n in re.findall(r'(?:functions|types|files|directories|comments|tests|symbols|anything|parameters|calls|loops|commits|people|C),? ([a-z])\b', q): names.setdefault(n, f'v{len(names)}')
    return re.sub(r'\b([a-z])\b', lambda m: names.get(m[1], m[1]), q)
code = lambda q: {c for c in re.findall(r'`([^`]*)`', q) if len(re.sub(r'\W|\$\w*', '', c)) > 4}
def examples():
    skill = open(root + '/skills/aperture/SKILL.md').read(); page = open(root + '/crates/query/src/language.md').read()
    for x in re.findall(r'\|\s*`+\s*(find .*?)\s*`+\s*\|', skill): yield 'skill', one(x)
    for x in re.findall(r'\n\n((?:    .*\n)+)', page): 
        if x.strip().startswith('find '): yield 'page', one(x)
texts = {'skill': open(root + '/skills/aperture/SKILL.md').read(), 'page': open(root + '/crates/query/src/language.md').read()}
bad = 0
for f in sorted(glob.glob(here + '/*.txt')):
    sets = [x.split('\n', 1)[1] for x in open(f).read().split('\n@ ')[1:]]
    shapes = {shape(q) for q in sets}; codes = set().union(*map(code, sets)) if sets else set()
    for where, t in texts.items():
        for c in sorted(c for c in codes if c in t): bad += 1; print(f'{os.path.basename(f)}: {where} has the code {c}')
    for where, x in examples():
        # One condition alone is a construct, which the page has to show, and no form of its own.
        why = ['form'] * (shape(x) in shapes and ' and ' in x) + ['code'] * bool(code(x) & codes)
        if why: bad += 1; print(f'{os.path.basename(f)}: {where} shares the {" and ".join(why)} of: {x}')
sys.exit(f'{bad} examples give a question away' if bad else 0)
