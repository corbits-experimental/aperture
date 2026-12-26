"""fresh.py PROJECT APERTURE OUT [--count N]: new questions that nothing was tuned on.

One model writes questions about the project; it is told what can be known of
one, and nothing about the query language. Two others each write a query for every question, with the page of the
language, and see what Aperture answers. A question is kept if both found the
same things, so that the reference does not rest on one reading of it. The
questions are then split by their hash into OUT-dev.txt, to look at, and
OUT-held.txt, of which nobody reads more than the totals. Take a project that is
public and that Aperture was not developed on."""
import argparse, hashlib, json, os, re, subprocess, sys
from concurrent.futures import ThreadPoolExecutor
here = os.path.dirname(os.path.abspath(__file__))
a = argparse.ArgumentParser(); a.add_argument('project'); a.add_argument('bin'); a.add_argument('out'); a.add_argument('--count', type=int, default=90); o = a.parse_args()
src = open(here + '/bench.py').read(); g = dict(json=json, re=re, os=os, subprocess=subprocess, shlex=__import__('shlex'), o=argparse.Namespace(bin=o.bin, project=o.project, skill=None))
for f in ('def ask(', 'def rows(', 'def same(', 'def query('):
    i = src.index(f); exec(re.match(r'.*\n(?:[ #].*\n)*', src[i:])[0], g)
def claude(model, system, said):
    env = {k: v for k, v in os.environ.items() if not k.startswith('CLAUDE')}
    return subprocess.run(['claude', '-p', said, '--model', model, '--system-prompt', system, '--tools', '', '--setting-sources', '', '--strict-mcp-config', '--no-session-persistence'], cwd=o.project, env=env, capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=600).stdout
def sh(*c): return subprocess.run(c, cwd=o.project, capture_output=True, text=True).stdout
def some(t, n):
    """Lines from all over it, the same ones each time."""
    l = t.strip().split('\n'); return '\n'.join(l[::max(1, -(-len(l) // n))])
about = 'Files, some of them:\n' + some(sh('git', 'ls-files', '*.ts', '*.tsx', '*.js', '*.rs', '*.go', '*.py'), 400) + '\n\nBranches and tags:\n' + some(sh('git', 'branch', '--format=%(refname:short)') + sh('git', 'tag', '--sort=-creatordate'), 20) + '\nLatest commits:\n' + sh('git', 'log', '--format=%as %an: %s', '-60') + '\nSome code:\n' + some(sh('git', 'grep', '-hE', r'^(export (async )?(function|class|interface) |func |pub fn |def |class )', '--', ':!*test*'), 150)
known = 'functions, types, files, directories, comments, tests, commits and people; what calls, uses, imports and implements what, directly or through others; length, complexity, parameters, whether exported or a test; the text of code and comments, and whether it is in a loop or a try block; who changed what and when, and all of this at older versions too; where a value flows; what may run before or after something else in a function'
topics = ['one definite thing: who calls, uses or imports it, what is in it, where it is', 'things that meet two or three conditions at once', 'counts, rankings, groups and pairs', 'history: what changed, came or went between two versions or dates, and by whom', 'things that lack something, such as a test, a caller or a check', 'reaching: through any number of calls, imports or steps of a value, or before and after within a function']
def write(t):
    return claude('opus', 'You are a developer who asks a colleague questions about a codebase.', f'{about}\n\nWrite {o.count // len(topics)} questions about this codebase, on: {t}.\nEach must have one definite answer, which is a list of things (functions, files, places, commits, people…) that can be worked out from the code and its git history. What can be known is: {known}. A third should be easy and two thirds need thought. The colleague does not see this list, so say what you mean without it. Name real things from above, and word them as people do. Ask one thing at a time, and do not repeat a kind of question. One question per line, nothing else.')
page = sh(o.bin, 'ask')
def solve(model, q):
    """The query and its answer, or why there is none."""
    talk = f'Question: {q}'
    for _ in range(4):
        t = claude(model, 'You write queries in the language that this page describes. Answer with one query in a code block. If the language cannot answer the question exactly, answer IMPOSSIBLE and say in one line what is missing.\n\n' + page, talk)
        if 'IMPOSSIBLE' in t: return None, 'impossible: ' + ' '.join(t.split())[:300]
        x = g['query'](t); d, e = g['ask'](x)
        if d is not None: return (x, d), '' if d['rows'] else 'nothing found: ' + ' '.join(x.split())
        talk += f'\n\nYou answered:\n{x}\n\nAperture said:\n{e}\n\nWrite the whole query again.'
    return None, 'refused: ' + ' '.join(x.split())
def one(q):
    """Two of three have to agree."""
    try:
        got, why = [], []
        for m in ('opus', 'sonnet', 'opus'):
            x, w = solve(m, q); why.append(w)
            if x and not w:
                if any(g['same'](x[1], y[1], y[0]) for y in got): return q, x[0], None
                got.append(x)
            if len(why) == 2 and not got: break
        return q, None, [w for w in why if w] + ['answered: ' + ' '.join(x[0].split()) for x in got]
    except Exception as e: return q, None, ['error: ' + repr(e)[:200]]
if __name__ == '__main__':
    with ThreadPoolExecutor(8) as ex:
        asked = list(dict.fromkeys(re.sub(r'^[-*\d. ]+', '', l).strip() for t in ex.map(write, topics) for l in t.split('\n') if l.strip().endswith(('?', '.'))))
        all = list(ex.map(one, asked))
    kept = [x[:2] for x in all if x[1]]
    open(o.out + '-lost.txt', 'w').write(''.join(f'@ {q}\n' + ''.join(f'  {w}\n' for w in why) for q, x, why in all if not x))
    kept.sort(key=lambda x: hashlib.sha256(x[0].encode()).hexdigest())
    for name, part in (('dev', kept[::2]), ('held', kept[1::2])):
        open(f'{o.out}-{name}.txt', 'w').write(f'Written by fresh.py about another project; see there.\n' + ''.join(f'\n@ {q}\n{r}\n' for q, r in part))
    print(f'{len(asked)} asked, {len(kept)} on which two agree')
