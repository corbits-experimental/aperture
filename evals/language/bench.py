"""bench.py SET [--url URL] [--tries N] [--guide FILE] [--show]: how well does a
model write the query language after reading its page once?

SET is `dev` or `held`, or the path of a file by fresh.py without `.txt`. The model answers at an OpenAI-compatible URL, such as
that of `llama-server -m MODEL.gguf -c 16384 -np 1 --jinja --port 8817`. Each
query is run on the shop, and its rows are compared with those of the query in
the file. A query that is refused goes back with its message, as an agent would
see it, up to N tries. A question can often be read in more than one way: with
--judge MODEL, a query that finds other rows is put beside the one in the file,
without saying which is which, and that model says whether it answers the question. With --show (dev only), what went wrong."""
import argparse, hashlib, json, os, re, shlex, subprocess, sys, time, urllib.request
from concurrent.futures import ThreadPoolExecutor
here = os.path.dirname(os.path.abspath(__file__))
a = argparse.ArgumentParser()
a.add_argument('set'); a.add_argument('--url', default='http://127.0.0.1:8817'); a.add_argument('--tries', type=int, default=3)
a.add_argument('--guide'); a.add_argument('--skill', help='a SKILL.md in place of the page; the model then writes whole commands'); a.add_argument('--show', action='store_true'); a.add_argument('--project', required=True); a.add_argument('--think', action='store_true'); a.add_argument('--save'); a.add_argument('--at-once', type=int, default=1)
a.add_argument('--claude', help='a model that Claude Code knows, in place of the one at --url')
a.add_argument('--look', action='store_true', help='show what a query finds, as an agent would see it, and let the model write a better one')
a.add_argument('--look', action='store_true', help='show what a query prints, as an agent would see it, so that the model can write a better one')
a.add_argument('--judge', help='a model that Claude Code knows')
a.add_argument('--answers', help='a JSON list of queries written elsewhere, one try each')
a.add_argument('--bin', default=os.path.join(here, '../../target/release/aperture'))
o = a.parse_args()
if (o.show or o.save) and o.set.endswith('held'): sys.exit('the held-out set only counts')
def ask(q, *more):
    p = subprocess.run([o.bin, '-C', o.project, '-n', '1000', '-f', 'json', 'ask', q, *more], capture_output=True, text=True, timeout=60, stdin=subprocess.DEVNULL)
    if p.returncode: return None, (p.stderr or p.stdout).strip()
    try: d = json.loads(p.stdout)['data']
    except ValueError: return None, p.stdout.strip() # such as --help
    # An explanation of the language is no answer yet.
    if d.get('columns') == []: return None, '\n'.join(d.get('notes', []))
    return d, ''
def rows(d):
    """What was found, without how sure and without columns that were not asked for."""
    n = len(d.get('columns', []))
    out = set()
    for r in d['rows']:
        r = [x if isinstance(x, (str, int, float)) else json.dumps(x, sort_keys=True) for x in r]
        out.add(tuple(str(x) for x in r))
    return out
def same(got, want, wanted):
    """The same things: each row of one holds the first cell of one of the other."""
    g, w = rows(got), rows(want)
    if g == w: return True
    if len(g) != len(w): return False
    pairs = re.search(r'find \w+ \w+, ', wanted) is not None
    key = (lambda r: frozenset(r[:2])) if pairs else (lambda r: r[0])
    if {key(r) for r in g} == {key(r) for r in w}: return True
    return all(any(set(x) & set(y) - {'yes', 'possibly', 'likely'} for y in w) for x in g)
guide = open(o.guide).read() if o.guide else subprocess.run([o.bin, '-C', o.project, 'ask'], capture_output=True, text=True).stdout
system = 'You write queries in the query language that this page describes. Answer with one query in a code block and nothing else.\n\n' + guide
page = subprocess.run([o.bin, '-C', o.project, 'ask'], capture_output=True, text=True).stdout
if o.skill: system = "You answer questions about the code in the current directory. Answer each with one `aperture ask '…'` command in a code block and nothing else. What it prints comes back, and you can go on from there.\n\n" + open(o.skill).read().split('---\n', 2)[2]
def claude(name, system, said):
    env = {k: v for k, v in os.environ.items() if not k.startswith('CLAUDE')}
    return subprocess.run(['claude', '-p', said, '--model', name, '--system-prompt', system, '--tools', '', '--setting-sources', '', '--strict-mcp-config', '--no-session-persistence'], cwd=o.project, env=env, capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=300).stdout
def judged(q, got, x, want, ref):
    """Whether the query answers the question, said by one who does not know which is which."""
    def shown(x, d): return f"{x}\n\nfinds {len(d['rows'])} rows" + (', the first 20:\n' if len(d['rows']) > 20 else ':\n') + '\n'.join(json.dumps(r)[:300] for r in d['rows'][:20])
    pair = [shown(x, got), shown(ref, want)]; turned = hashlib.sha256(q.encode()).digest()[0] % 2
    if turned: pair.reverse()
    t = claude(o.judge, 'Two colleagues each wrote a query to answer the same question about a code base. Judge each on its own: would someone who asked this question get a correct and complete answer from what it finds? Extra columns, another order, and a list where a count was asked for are fine. Another reasonable reading of the question is fine. Not fine: things missing that the question asks for, things found that it does not ask for, a condition of the question left out, or a query that means something else than the question. Either, both or neither may be right. The language the queries are written in:\n\n' + page, f'The question: {q}\n\nQuery A:\n{pair[0]}\n\nQuery B:\n{pair[1]}\n\nSay in one sentence for each what is right or wrong, then end with one line: A yes|no, B yes|no')
    m = re.findall(r'A:? \W*(yes|no)\W+B:? \W*(yes|no)', t, re.I)
    if not m: return None, t
    v = [w.lower() == 'yes' for w in m[-1]]
    return v[turned], t
def model(messages):
    if o.claude:
        said = '\n\n'.join(('You answered:\n' if m['role'] == 'assistant' else '') + m['content'] for m in messages[1:])
        return claude(o.claude, messages[0]['content'], said)
    b = json.dumps({'messages': messages, 'temperature': 0, 'max_tokens': 6000 if o.think else 250, 'cache_prompt': True, 'chat_template_kwargs': {'enable_thinking': o.think}}).encode()
    r = urllib.request.urlopen(urllib.request.Request(o.url + '/v1/chat/completions', b, {'Content-Type': 'application/json'}), timeout=600)
    return json.load(r)['choices'][0]['message']['content'] or ''
def query(t):
    m = re.findall(r'```[a-z]*\n(.*?)\n\s*```', t, re.S)
    m = m or re.findall(r'^```(?:[a-z]+ (?=aperture))?(.*?)```', t, re.S | re.M)
    t = (m[-1] if m else t).strip()
    if t.startswith('aperture '):
        # What a shell would hand over; anything but `ask` is left as it is, and refused.
        try: w = shlex.split(t)
        except ValueError: return t
        if w[1:2] == ['ask']: return re.sub(r'(^| )(-f|--format|-n|--limit) \S+|(^| )--bare', '', ' '.join(w[2:])).strip()
    return t
written = json.load(open(o.answers)) if o.answers else None
def one(c):
    q, ref = c
    want, e = ask(ref)
    if want is None: return q, 'reference refused', [ref, e]
    talk, log = [{'role': 'system', 'content': system}, {'role': 'user', 'content': q}], []
    kept = None # with --look: the last answer that was printed
    for n in range(1 if written else o.tries):
        t = written[cases.index(c)] if written else model(talk); x = query(t)
        if kept and ('DONE' in t or x == kept[1]): break
        if o.skill and not x: # `aperture ask` alone: reading is no try
            log.append('(read the page)'); talk += [{'role': 'assistant', 'content': t}, {'role': 'user', 'content': page}]; t = model(talk); x = query(t)
        if o.skill and re.match(r'aperture (?!ask)', x): # which may well be the better answer, but is not what is tried here
            log.append(x); talk += [{'role': 'assistant', 'content': t}, {'role': 'user', 'content': 'Only `aperture ask` can be run here. Write a query.'}]; t = model(talk); x = query(t)
        if o.skill and x and not re.search(r'\b(find|define)\b', x): # plain words, or --help: also reading, which is no try the first time
            said = subprocess.run([o.bin, '-C', o.project, 'ask', *shlex.split(x if x.startswith('-') else shlex.quote(x))], capture_output=True, text=True, timeout=60, stdin=subprocess.DEVNULL).stdout
            log += [x, '(was shown queries)']; talk += [{'role': 'assistant', 'content': t}, {'role': 'user', 'content': said}]; t = model(talk); x = query(t)
        got, e = ask(x); log += [x, e]
        if got is not None:
            kept = got, x, n
            if not o.look or n + 1 == o.tries: break
            said = subprocess.run([o.bin, '-C', o.project, '-n', '20', '-f', 'text', 'ask', x], capture_output=True, text=True, timeout=60, stdin=subprocess.DEVNULL).stdout.strip()
            talk += [{'role': 'assistant', 'content': t}, {'role': 'user', 'content': f'It prints:\n\n{said}\n\nIf this answers the question, say DONE and nothing else. If not, write a better query.'}]
            continue
        talk += [{'role': 'assistant', 'content': t}, {'role': 'user', 'content': e + '\n\nWrite the whole query again.'}]
    if not kept: return q, 'refused', log
    got, x, n = kept
    if same(got, want, ref): return q, n + 1, log
    log += ['want ' + ref, f"{len(rows(got))} rows, not {len(rows(want))}"]
    if not o.judge: return q, 'other rows', log
    yes, why = judged(q, got, x, want, ref)
    return q, 'another way' if yes else 'other rows', log + [why]
cases = [tuple(x.strip().split('\n', 1)) for x in open(os.path.join(here, o.set + '.txt')).read().split('\n@ ')[1:]]
t = time.time()
with ThreadPoolExecutor(o.at_once) as ex: done = list(ex.map(one, cases))
n = len(done); first = sum(d[1] == 1 for d in done); right = sum(isinstance(d[1], int) for d in done)
print(f"{o.set}: right at once {first}/{n} ({first / n:.0%}), after messages {right}/{n} ({right / n:.0%}), {f"another way {sum(d[1] == 'another way' for d in done)}, " if o.judge else ''}other rows {sum(d[1] == 'other rows' for d in done)}, still refused {sum(d[1] == 'refused' for d in done)}, bad reference {sum(d[1] == 'reference refused' for d in done)}; {sum('(read the page)' in d[2] for d in done)} read the page; {time.time() - t:.0f} s")
if o.show:
    for q, r, log in done:
        if r not in (1, 'another way'): print(f"\n=== {r}: {q}\n" + '\n--\n'.join(l for l in log if l))
if o.save: json.dump(done, open(o.save, 'w'), indent=1)
