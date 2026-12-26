"""bench.py SET --bin APERTURE --project DIR: does someone who has only a
question find the command that answers it?

SET is `dev` (odd numbers in questions.txt) or `held` (even). The project is a
git repository that the questions name things of, with a branch `before`. The
model sees what the tool prints and nothing else. It runs one command after
another until it names the one that answers the question, or gives up after
--steps. What counts is that last command: see accept.txt.

--commands FILE grades instead what someone else chose: lines `number command`.
With --show (dev only), what happened in each case that failed."""
import argparse, json, os, re, shlex, subprocess, sys, tempfile, time, urllib.request
from concurrent.futures import ThreadPoolExecutor
here = os.path.dirname(os.path.abspath(__file__))
a = argparse.ArgumentParser()
a.add_argument('set', choices=['dev', 'held']); a.add_argument('--bin', required=True); a.add_argument('--project', required=True)
a.add_argument('--url', default='http://127.0.0.1:8817'); a.add_argument('--steps', type=int, default=8); a.add_argument('--at-once', type=int, default=4)
a.add_argument('--chars', type=int, default=16000, help='how much of an answer the model is shown'); a.add_argument('--show', action='store_true'); a.add_argument('--commands'); a.add_argument('--save'); a.add_argument('--skill', help='a SKILL.md that the model has read')
o = a.parse_args()
if o.show and o.set == 'held': sys.exit('the held-out set only counts')
o.bin = os.path.abspath(o.bin)
REV = r'(?=.*\bbefore\b).*'
lines = lambda f: [l.rstrip('\n') for l in open(os.path.join(here, f)) if l.strip() and l[0] != '#']
wanted = {}
for l in lines('accept.txt'):
    n, who, how = [x.strip() for x in l.split(' | ', 2)]
    wanted[n] = who, [x.strip() for x in how.split(' ; ')]
questions = [(l[:2], l[3:]) for l in lines('questions.txt') if int(l[:2]) % 2 == (o.set == 'dev')]
NOT = {'trust', 'precise', 'mcp', 'serve', 'import', 'annotate', 'backfill', 'query'}   # they change things or start programs
# A directory whose only program is `aperture`, so that messages name it as they would.
bindir = tempfile.mkdtemp(); os.symlink(o.bin, bindir + '/aperture')
def run(line):
    try: w = shlex.split(line)
    except ValueError as e: return 2, f'sh: {e}'
    if w and w[0] == 'aperture': w = w[1:]
    else: return 127, 'Only the command `aperture` can be run here, without pipes.'
    if any(x in ('|', '>', '&&', ';', '2>&1', '||') for x in w): return 2, 'Pipes and redirections are not available here.'
    if w and w[0] in NOT: return 2, 'This command is not available here.'
    try: p = subprocess.run([bindir + '/aperture', *w], cwd=o.project, capture_output=True, text=True, timeout=90, stdin=subprocess.DEVNULL)
    except subprocess.TimeoutExpired: return 1, 'Stopped after 90 seconds.'
    return p.returncode, (p.stdout + p.stderr).strip()
def plain(line):
    """The command without `aperture` and options that only shape the output."""
    try: w = shlex.split(line)
    except ValueError: return []
    out, i = [], 1 if w[:1] == ['aperture'] else 0
    while i < len(w):
        if w[i] in ('-f', '--format', '-n', '--limit', '--cursor', '-C', '--root'): i += 2; continue
        if not re.match(r'(-f.+|--format=.*|--limit=.*|-n\d+|--bare|limit=\d+)$', w[i]): out.append(w[i])
        i += 1
    return out
def found(q):
    code, t = run('aperture -f json -n 2000 ask ' + shlex.quote(q))
    if code: return None
    return [{json.dumps(x, sort_keys=True) for x in r} for r in json.loads(t)['data']['rows']], {json.dumps(r[0], sort_keys=True) for r in json.loads(t)['data']['rows']}
def right(n, line):
    w = plain(line)
    if not w or '--help' in w or '-h' in w: return False
    s = ' '.join(w)
    for h in wanted[n][1]:
        if h.startswith('= '):
            if w[0] == 'ask' and len(w) > 1:
                got, want = found(' '.join(w[1:])), found(h[2:])
                # the same number of rows, and each thing that was to be found in one of them
                if got and want and want[1] and len(got[0]) == len(want[0]) and want[1] <= set().union(*got[0]): return True
        elif re.fullmatch(re.sub(r' rev$', lambda _: r' ' + REV, h) + ('' if h.endswith(' rev') or h.endswith('*') else r'( .*)?'), s) and run(line)[0] in (0, 4): return True
    return False
TASK = '''You have one tool: the command line program `aperture`, which answers questions about the source code in the current directory. You do not know it yet. Find the one command that best answers the user's question.

Each time, reply with exactly one line and nothing else:
RUN aperture ...      to run a command and see what it prints (you may look around, `aperture` or `aperture --help` are good starts)
ANSWER aperture ...   when you know the one command whose output answers the question

You have at most %d turns. Do not answer in prose.''' % o.steps
if o.skill: TASK += '\n\nYou have read this about it:\n\n' + open(o.skill).read().split('---\n', 2)[2]
def model(messages):
    b = json.dumps({'messages': messages, 'temperature': 0, 'max_tokens': 200, 'cache_prompt': True, 'chat_template_kwargs': {'enable_thinking': False}}).encode()
    r = json.load(urllib.request.urlopen(urllib.request.Request(o.url + '/v1/chat/completions', b, {'Content-Type': 'application/json'}), timeout=900))
    return r['choices'][0]['message']['content'] or ''
def one(c):
    n, q = c
    talk = [{'role': 'system', 'content': TASK}, {'role': 'user', 'content': q}]; log, read = [], 0
    for step in range(o.steps):
        t = model(talk).strip()
        m = re.search(r'^\W*(RUN|ANSWER)\W+(aperture.*?)`?\s*$', t, re.M)
        if m and m[1] == 'ANSWER': log.append('ANSWER ' + m[2]); return dict(n=n, q=q, answer=m[2], steps=step + 1, read=read, log=log)
        if m: code, out = run(m[2]); log.append(f'RUN {m[2]}  -> {code}, {len(out)} chars')
        else: out = 'Reply with one line that starts with RUN or ANSWER.'; log.append('?? ' + t[:100])
        if len(out) > o.chars: out = out[:o.chars] + f'\n… {len(out) - o.chars} more characters were cut off'
        if step == o.steps - 2: out += '\n\nThis is your last turn: reply with ANSWER.'
        read += len(out); talk += [{'role': 'assistant', 'content': t}, {'role': 'user', 'content': out or '(no output)'}]
    return dict(n=n, q=q, answer=None, steps=o.steps, read=read, log=log)
t0 = time.time()
if o.commands:
    said = {l[:2]: l[3:].strip() for l in open(o.commands) if re.match(r'\d\d ', l)}
    done = [dict(n=n, q=q, answer=said.get(n), steps=0, read=0, log=[str(said.get(n))]) for n, q in questions]
else:
    # Each question is written down once it is answered, so a stopped run goes on where it was.
    before = {d['n']: d for d in map(json.loads, open(o.save + '.part'))} if o.save and os.path.exists(o.save + '.part') else {}
    def kept(c):
        if c[0] in before: return before[c[0]]
        d = one(c)
        if o.save:
            with open(o.save + '.part', 'a') as f: f.write(json.dumps(d) + '\n')
        return d
    with ThreadPoolExecutor(o.at_once) as p: done = list(p.map(kept, questions))
for d in done: d['right'] = bool(d['answer']) and right(d['n'], d['answer'])
if o.save: json.dump(done, open(o.save, 'w'), indent=1)
if o.show:
    for d in done:
        if not d['right']: print(d['n'], d['q'], *('   ' + x for x in d['log']), '   wanted ' + ' ; '.join(wanted[d['n']][1]), sep='\n')
for who in ('both', 'new'):
    c = [d for d in done if wanted[d['n']][0] == who]; k = max(len(c), 1)
    print(f"{o.set}, {'questions both versions can answer' if who == 'both' else 'questions only the new version can answer'}: right {sum(d['right'] for d in c)}/{len(c)}, no answer {sum(not d['answer'] for d in c)}, {sum(d['steps'] for d in c) / k:.1f} turns and {sum(d['read'] for d in c) / k / 1000:.1f}k characters read each")
print(f'{time.time() - t0:.0f} s')
