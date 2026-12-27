"""session.py SET… --bin APERTURE --project DIR --skill SKILL.md --model MODEL:
is a real agent's answer better with Aperture than without?

Each question of the files SET (as bench.py reads them) is asked twice, each
time in a new Claude Code session in a clone of the project: once with the skill
and the program, once with neither. Both may read, search and use Git. Then a
judge that can do the same, but has no Aperture, gets both answers in an order
that says nothing, checks them against the code, and says of each whether it is
right. The queries in SET are not used: they rest on Aperture itself.

Only totals are printed, so that sets nobody may read can be used. --save FILE
keeps everything, for sets that one may."""
import argparse, collections, hashlib, json, os, re, shutil, subprocess, sys, tempfile, time
from concurrent.futures import ThreadPoolExecutor
a = argparse.ArgumentParser(); a.add_argument('set', nargs='+')
for x in ('bin', 'project', 'skill', 'model'): a.add_argument('--' + x, required=True)
a.add_argument('--judge', default='opus'); a.add_argument('--every', type=int, default=1); a.add_argument('--at-once', type=int, default=3); a.add_argument('--turns', type=int, default=40); a.add_argument('--save')
o = a.parse_args()
questions = [' '.join(b.split('\n')[0][2:].split()) for f in o.set for b in re.split(r'\n(?=@ )', open(f).read()) if b.startswith('@ ')][::o.every]
at = tempfile.mkdtemp()
def clone(name):
    d = f'{at}/{name}/project'; os.makedirs(os.path.dirname(d)); subprocess.run(['git', 'clone', '-q', os.path.abspath(o.project), d], check=True)
    with open(d + '/.git/info/exclude', 'a') as f: f.write('.claude\n.aperture\n')
    return d
with_it, without = clone('a'), clone('b')
os.makedirs(at + '/bin'); os.symlink(os.path.abspath(o.bin), at + '/bin/aperture')
os.makedirs(with_it + '/.claude/skills/aperture'); shutil.copy(o.skill, with_it + '/.claude/skills/aperture/SKILL.md')
# A program of this name that is installed already would help the wrong one.
bare = {k: v for k, v in os.environ.items() if not k.startswith('CLAUDE')}
bare['PATH'] = ':'.join(p for p in os.environ['PATH'].split(':') if not os.path.exists(p + '/aperture'))
env = bare | {'PATH': at + '/bin:' + bare['PATH']}
subprocess.run(['aperture', 'index'], cwd=with_it, env=env, capture_output=True, check=True)
SEE = ['Bash(git log:*)', 'Bash(git diff:*)', 'Bash(git show:*)', 'Bash(git blame:*)', 'Bash(git shortlog:*)', 'Bash(git grep:*)', 'Bash(ls:*)', 'Bash(cat:*)', 'Bash(grep:*)', 'Bash(rg:*)', 'Bash(head:*)', 'Bash(tail:*)', 'Bash(sort:*)', 'Bash(uniq:*)', 'Bash(wc:*)', 'Bash(find:*)', 'Read', 'Grep', 'Glob']
def session(said, model, d, env, more=()):
    t = time.time()
    try: p = subprocess.run(['claude', '-p', said, '--model', model, '--output-format', 'stream-json', '--verbose', '--setting-sources', 'project', '--strict-mcp-config', '--no-session-persistence', '--max-turns', str(o.turns), '--tools', 'Bash,Read,Grep,Glob,Skill', '--allowedTools', ','.join(SEE + list(more))], cwd=d, env=env, capture_output=True, text=True, timeout=900, stdin=subprocess.DEVNULL).stdout
    except subprocess.TimeoutExpired: p = ''
    end, used, ran = {}, 0, []
    for l in p.split('\n'):
        try: e = json.loads(l)
        except ValueError: continue
        if e.get('type') == 'result': end = e
        if e.get('type') == 'assistant': ran += [b['input'].get('command') or b['name'] + ' ' + json.dumps(b['input']) for b in e['message']['content'] if isinstance(b, dict) and b.get('type') == 'tool_use']
        if e.get('type') == 'assistant': used += sum(b.get('type') == 'tool_use' and bool(re.search(r'\baperture\b', b['input'].get('command', ''))) for b in e['message']['content'] if isinstance(b, dict))
    return dict(answer=end.get('result') or '', cost=end.get('total_cost_usd') or 0, turns=end.get('num_turns') or 0, s=time.time() - t, used=used, ran=ran)
JUDGE = """Someone asked this about the code base in this directory:

%s

Two colleagues answered.

ANSWER 1:
%s

ANSWER 2:
%s

Find out from the code and its history what is true, then judge each on its own: `right` if someone who relied on it would be told what they asked, truly and without a gap that matters; `partly` if the main point is true but something that was asked for is missing or wrong; `wrong` otherwise, also if there is no answer. Neither length, style nor how they found it counts. End with one line: VERDICT 1=right|partly|wrong 2=right|partly|wrong"""
def one(q):
    x = session(q, o.model, with_it, env, ['Bash(aperture:*)', 'Skill']); y = session(q, o.model, without, bare)
    turn = hashlib.sha1(q.encode()).digest()[0] % 2; v = (y, x) if turn else (x, y)
    # What a tool prints would give away who used it.
    hide = lambda t: re.sub(r'(?i)`?\baperture\b`?', 'the search', t)[:12000] or '(none)'
    j = session(JUDGE % (q, hide(v[0]['answer']), hide(v[1]['answer'])), o.judge, without, bare)
    m = re.findall(r'VERDICT\W*1\W*=\W*(\w+)\W+2\W*=\W*(\w+)', j['answer'])
    said = list(m[-1]) if m else ['unjudged'] * 2
    return dict(q=q, x=x, y=y, judge=j, said=said[::-1] if turn else said)
done = list(ThreadPoolExecutor(o.at_once).map(one, questions)); k = len(done)
if o.save: json.dump(done, open(o.save, 'w'), indent=1)
for i, (key, name) in enumerate((('x', 'with'), ('y', 'without'))):
    c = collections.Counter(d['said'][i] for d in done); s = lambda f: sum(d[key][f] for d in done)
    print(f"{o.model} {name}: right {c['right']}, partly {c['partly']}, wrong {c['wrong']}, unjudged {c['unjudged']} of {k}; ${s('cost'):.2f}, {s('turns') / k:.1f} steps and {s('s') / k:.0f} s each; used it in {sum(d[key]['used'] > 0 for d in done)}")
best = [('wrong', 'partly', 'right').index(d['said'][0]) - ('wrong', 'partly', 'right').index(d['said'][1]) for d in done if 'unjudged' not in d['said']]
print(f"better with {sum(b > 0 for b in best)}, better without {sum(b < 0 for b in best)}, alike {sum(b == 0 for b in best)}; judging ${sum(d['judge']['cost'] for d in done):.2f}")
shutil.rmtree(at)
