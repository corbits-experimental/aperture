"""agent.py SET --bin APERTURE --project DIR --model MODEL [--skill SKILL.md]:
does a real agent reach for Aperture by itself, and use it well?

Each question is a new Claude Code session in the project, with the skill
installed there and nothing said about it. The agent may read, search and run
`aperture`. Counted: sessions that ran `aperture` at all, that ran a command
which answers the question (accept.txt), commands that were refused, and what
the session cost. Uses the account that `claude` is signed in to.

--quick is for working on the wording: a session ends with the first command
that answers the question, after five that do not, or after four steps without
Aperture. --told TEXT gives the agent a sentence about Aperture, as a line in a
project's own instructions would; use it without --skill."""
import argparse, json, os, re, shutil, subprocess, sys, tempfile, threading, time
from concurrent.futures import ThreadPoolExecutor
here = os.path.dirname(os.path.abspath(__file__))
a = argparse.ArgumentParser()
a.add_argument('set', choices=['dev', 'held']); a.add_argument('--bin', required=True); a.add_argument('--project', required=True); a.add_argument('--model', required=True)
a.add_argument('--skill'); a.add_argument('--quick', action='store_true'); a.add_argument('--told', help='a sentence for the agent, in place of a skill'); a.add_argument('--every', type=int, default=1); a.add_argument('--at-once', type=int, default=4); a.add_argument('--show', action='store_true'); a.add_argument('--save')
o = a.parse_args()
if o.show and o.set == 'held': sys.exit('the held-out set only counts')
# The same grading as for a model that only names a command.
argv, sys.argv = sys.argv, ['bench.py', o.set, '--bin', o.bin, '--project', o.project, '--commands', os.devnull]
import io, contextlib
g = {'__file__': here + '/bench.py', '__name__': 'grading'}
with contextlib.redirect_stdout(io.StringIO()): exec(compile(open(here + '/bench.py').read(), 'bench.py', 'exec'), g)
sys.argv = argv
# To someone who was told nothing, `before` is a word and not a branch.
REV = 'release-1.4'
at = tempfile.mkdtemp(); project = at + '/project'
subprocess.run(['git', 'clone', '-q', o.project, project], check=True)
subprocess.run(['git', '-C', project, 'branch', '-f', REV, 'origin/before'], check=True, capture_output=True)
if o.skill: os.makedirs(project + '/.claude/skills/aperture'); shutil.copy(o.skill, project + '/.claude/skills/aperture/SKILL.md')
with open(project + '/.git/info/exclude', 'a') as f: f.write('.claude\n.aperture\n')
env = {k: v for k, v in os.environ.items() if not k.startswith('CLAUDE')} | {'PATH': g['bindir'] + ':' + os.environ['PATH']}
subprocess.run(['aperture', 'index'], cwd=project, env=env, capture_output=True)
def one(c):
    n, q = c[0], re.sub(r'(the )?`before`( branch)?', f'`{REV}`', c[1])
    t = time.time()
    told = ['--append-system-prompt', o.told] if o.told else []
    p = subprocess.Popen(['claude', '-p', q, '--model', o.model, '--output-format', 'stream-json', '--verbose', '--setting-sources', 'project', '--strict-mcp-config', '--no-session-persistence', '--max-turns', '25', *told,
        '--tools', 'Bash,Read,Grep,Glob,Skill', '--allowedTools', 'Bash(aperture:*),Bash(git log:*),Bash(git diff:*),Bash(ls:*),Bash(cat:*),Bash(grep:*),Bash(rg:*),Bash(head:*),Bash(wc:*),Read,Grep,Glob,Skill'], cwd=project, env=env, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, stdin=subprocess.DEVNULL)
    late = threading.Timer(60 if o.quick else 900, p.kill); late.start()
    ran, bad, other, skill, end, calls, hit = [], 0, 0, False, {}, {}, None
    for l in p.stdout:
        try: e = json.loads(l)
        except ValueError: continue
        if e.get('type') == 'result': end = e
        for b in (e.get('message') or {}).get('content') or [] if e.get('type') in ('assistant', 'user') else []:
            if not isinstance(b, dict): continue
            if b.get('type') == 'tool_use':
                if b['name'] == 'Skill': skill = True
                elif b['name'] == 'Bash' and re.search(r'\baperture\b', b['input'].get('command', '')):
                    calls[b['id']] = b['input']['command']; ran.append(b['input']['command'])
                    if hit is None and any(g['right'](n, x.replace('origin/' + REV, 'before').replace(REV, 'before')) for x in split(ran[-1])): hit = len(ran)
                else: other += 1
            if b.get('type') == 'tool_result' and b.get('tool_use_id') in calls and (b.get('is_error') or re.match(r'\W*(Exit code \d+\W+)?error:', str(b.get('content')))): bad += 1
        if o.quick and (hit or len(ran) >= 5 or not ran and other >= 4): p.kill(); break
    late.cancel(); p.stdout.close(); p.wait()
    return dict(n=n, q=q, skill=skill, ran=ran, right=bool(hit), first=hit == 1, bad=bad, other=other, cost=end.get('total_cost_usd') or 0, turns=end.get('num_turns') or 0, s=time.time() - t, answer=end.get('result'))
def split(line):
    """The `aperture` commands in a line of shell; quotes protect what is in them."""
    out, cur, quote = [], '', None
    for c in line + '\n':
        if quote: quote = None if c == quote else quote
        elif c in '\'"': quote = c
        elif c == '>': cur = re.sub(r'\s\d?$', '', cur); out.append(cur); cur = ''; continue
        elif c in '|;&\n': out.append(cur); cur = ''; continue
        cur += c
    return [x.strip() for x in out if x.strip().startswith('aperture ')]
done = list(ThreadPoolExecutor(o.at_once).map(one, g['questions'][::o.every]))
if o.save: json.dump(done, open(o.save, 'w'), indent=1)
k = len(done)
if o.show:
    for d in done:
        if not d['right'] or d['bad']: print(d['n'], d['q'], *('   ' + r[:300] for r in d['ran']), f"   {'right' if d['right'] else 'NOT RIGHT'}, {d['bad']} refused, {d['other']} other tools", sep='\n')
n = lambda key: sum(bool(d[key]) for d in done)
print(f"{o.model}, {o.set}, {'with the skill' if o.skill else 'told of it' if o.told else 'not told'}: loaded the skill {n('skill')}, used aperture {n('ran')}, right command {n('right')}, at the first try {n('first')}, of {k}; refused {sum(d['bad'] for d in done)} of {sum(len(d['ran']) for d in done)} commands, {sum(d['other'] for d in done) / k:.1f} other tools each, {max(d['s'] for d in done):.0f} s at most" + ('' if o.quick else f", {sum(d['turns'] for d in done) / k:.1f} turns each, ${sum(d['cost'] for d in done):.2f}"))
