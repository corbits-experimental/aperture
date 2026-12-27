"""run.py QUESTIONS.jsonl... --project DIR --bin APERTURE --skill SKILL.md --model MODEL [--save FILE]:
does an agent answer questions about a whole code base better with Aperture?

Each question that questions.py wrote is asked in two new Claude Code sessions
in clones of the project: with the skill and the program, and with neither.
Both may read, search, use Git and run small programs of their own. The answer
is a list, and is compared with the one that the compiler or Git gave: no model
judges. `exact` is neither one too many nor one missing; `found` and `right`
are recall and precision, on average.

--print shows each question's result; leave it out for held-out ones."""
import argparse, collections, json, os, re, shutil, subprocess, tempfile, time
from concurrent.futures import ThreadPoolExecutor
a = argparse.ArgumentParser(); a.add_argument('set', nargs='+')
for x in ('bin', 'project', 'skill', 'model'): a.add_argument('--' + x, required=True)
a.add_argument('--at-once', type=int, default=3); a.add_argument('--turns', type=int, default=60); a.add_argument('--minutes', type=float, default=15); a.add_argument('--save'); a.add_argument('--print', action='store_true'); a.add_argument('--only', default=''); a.add_argument('--arms', default='with,without')
o = a.parse_args()
questions = [q for f in o.set for q in map(json.loads, open(f)) if re.match(o.only or '', q['id'])]
at = tempfile.mkdtemp()
def clone(name):
    d = f'{at}/{name}/project'; os.makedirs(os.path.dirname(d)); subprocess.run(['git', 'clone', '-q', os.path.abspath(o.project), d], check=True)
    with open(d + '/.git/info/exclude', 'a') as f: f.write('.claude\n.aperture\n')
    return d
os.makedirs(at + '/bin'); os.symlink(os.path.abspath(o.bin), at + '/bin/aperture')
# A program of this name that is installed already would help the wrong one.
bare = {k: v for k, v in os.environ.items() if not k.startswith('CLAUDE')}
bare['PATH'] = ':'.join(p for p in os.environ['PATH'].split(':') if not os.path.exists(p + '/aperture'))
env = bare | {'PATH': at + '/bin:' + bare['PATH']}; arms = {}
for arm in o.arms.split(','):
    d = clone(arm); arms[arm] = d
    if arm == 'with':
        os.makedirs(d + '/.claude/skills/aperture'); shutil.copy(o.skill, d + '/.claude/skills/aperture/SKILL.md')
        subprocess.run(['aperture', 'index'], cwd=d, env=env, capture_output=True, check=True)
SEE = [f'Bash({c}:*)' for c in 'git log|git diff|git show|git blame|git grep|git ls-files|git ls-tree|git rev-list|git cat-file|ls|cat|grep|rg|head|tail|sort|uniq|wc|find|sed|awk|cut|tr|comm|xargs|python3|node|go|jq|echo|cd|mkdir|tee|for|while'.split('|')] + ['Read', 'Grep', 'Glob', 'Write']
END = '\n\nOnly read this project: change nothing in it. Files of your own go to a new directory under /tmp. End your answer with one line that is a JSON array of strings: all that you found, and nothing you do not believe to be right.'
def session(said, arm):
    t = time.time(); e = env if arm == 'with' else bare
    try: p = subprocess.run(['claude', '-p', said + END, '--model', o.model, '--output-format', 'stream-json', '--verbose', '--setting-sources', 'project', '--strict-mcp-config', '--no-session-persistence', '--max-turns', str(o.turns), '--tools', 'Bash,Read,Grep,Glob,Write' + (',Skill' if arm == 'with' else ''), '--allowedTools', *SEE, *(['Bash(aperture:*)', 'Skill'] if arm == 'with' else [])], cwd=arms[arm], env=e, capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=o.minutes * 60).stdout
    except subprocess.TimeoutExpired as x: p = (x.stdout or b'').decode() if isinstance(x.stdout, bytes) else x.stdout or ''
    end, ran = {}, []
    for l in p.split('\n'):
        try: m = json.loads(l)
        except ValueError: continue
        if m.get('type') == 'result': end = m
        if m.get('type') == 'assistant': ran += [b['input'].get('command') or b['name'] + ' ' + json.dumps(b['input'])[:300] for b in m['message']['content'] if isinstance(b, dict) and b.get('type') == 'tool_use']
    u = end.get('usage') or {}
    return dict(answer=end.get('result') or '', cost=end.get('total_cost_usd') or 0, turns=end.get('num_turns') or len(ran), s=time.time() - t, ran=ran, tokens=sum(u.get(k) or 0 for k in ('input_tokens', 'output_tokens', 'cache_creation_input_tokens', 'cache_read_input_tokens')), ended=bool(end.get('result')), used=sum(bool(re.search(r'\baperture\b', r)) for r in ran))
def said(answer):
    for l in reversed(re.findall(r'\[[^\[\]]*\]', answer.replace('`', ''))):
        try: v = json.loads(l)
        except ValueError: continue
        if all(isinstance(x, str) for x in v): return v
    return []
def plain(x):
    """`a/b.go#(*T).Name` and `./a/b.go:T.Name` are the same."""
    x = re.sub(r'^\./', '', x.strip()); m = re.match(r'([^#]+?\.\w+)(?:#|::|:)(.+)$', x)
    if not m: return x
    n = re.sub(r'[()*\s]', '', m[2]); return m[1] + '#' + re.sub(r'\[.*?\]', '', n)
def grade(q, r):
    want, got = set(map(plain, q['answer'])), set(map(plain, said(r['answer']))); both = len(want & got)
    return dict(exact=want == got, found=both / len(want), right=both / len(got) if got else 0.0, missing=sorted(want - got), extra=sorted(got - want))
jobs = [(q, arm) for q in questions for arm in arms]
so_far = []
def one(job):
    q, arm = job; r = session(q['ask'], arm); d = dict(id=q['id'], kind=q['kind'], ask=q['ask'], arm=arm, **r, **grade(q, r))
    so_far.append(d)
    if o.save: json.dump(so_far, open(o.save, 'w'))
    if o.print: print(f"{d['id']:14} {d['arm']:8} {'exact' if d['exact'] else '     '} found {d['found']:4.0%} right {d['right']:4.0%} ${d['cost']:.2f} {d['turns']:3} steps {d['s']:4.0f} s{'' if d['ended'] else ' NOT ENDED'}", flush=True)
    return d
done = list(ThreadPoolExecutor(o.at_once).map(one, jobs))
if o.save: json.dump(done, open(o.save, 'w'), indent=1)
def line(name, v):
    k = len(v); m = lambda f: sum(d[f] for d in v) / k
    print(f"{name:24} exact {sum(d['exact'] for d in v):2}/{k:<2} found {m('found'):4.0%} right {m('right'):4.0%}  ${m('cost'):.2f} {m('turns'):4.1f} steps {m('s'):4.0f} s {m('tokens') / 1000:5.0f}k tokens  unfinished {sum(not d['ended'] for d in v)}, used it {sum(d['used'] > 0 for d in v)}")
for kind in dict.fromkeys(d['kind'] for d in done):
    for arm in arms: line(f'{kind} {arm}', [d for d in done if d['kind'] == kind and d['arm'] == arm])
for arm in arms: line(f'ALL {o.model} {arm}', [d for d in done if d['arm'] == arm])
shutil.rmtree(at)
