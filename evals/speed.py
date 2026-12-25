"""speed.py PROJECT BIN [BIN ...]: what common questions cost with each build,
and whether all builds give the same answers.

Counts instructions, which do not depend on what else the machine is doing;
wall time and memory are the best of three. macOS only (`/usr/bin/time -l`)."""
import hashlib, re, subprocess, sys
project, bins = sys.argv[1], sys.argv[2:]
ASKS = {
    'status': ['status'],
    'nobody calls': ['ask', 'find functions f where nothing calls f and f.lines > 60'],
    'calls+ main': ['ask', 'find functions f where f calls+ "main"'],
    'implements': ['ask', 'find types t, types u where t implements u limit 500'],
    'counts callers': ['ask', 'find functions f where count(functions g where g calls f and not g.is_test) > 20'],
    'same name': ['ask', 'find functions f, functions g where f calls g and f.name = g.name limit 300'],
    'call path': ['ask', 'find call path from (functions f where f.name = "main") to (functions g where g.lines > 400)'],
    'outline': ['ask', 'find functions f where f.lines > 300 show f, f.lines'],
    'directory-cycles': ['analyze', 'directory-cycles'],
    'unused': ['analyze', 'unused'],
    'risk': ['analyze', 'risk'],
    'callers': ['callers', 'open'],
    'map': ['map'],
}
def once(b, args):
    # `timeout` stands outside of `time`, which would else measure it.
    p = subprocess.run(['timeout', '20', '/usr/bin/time', '-l', b, '-C', project, '-f', 'compact', *args], capture_output=True, text=True)
    if p.returncode == 124: return 999, 20, 0, 'too slow'
    n = lambda w: float(re.search(r'([\d.]+)\s+' + w, p.stderr).group(1))
    return n('instructions retired') / 1e9, n('real'), n('peak memory') / 1e6, hashlib.sha1(p.stdout.encode()).hexdigest()[:6] + str(p.returncode)
for b in bins: subprocess.run([b, '-C', project, 'index'], capture_output=True)
print(f"{'billion instructions, s, MB':28}" + ''.join(f"{b.rsplit('/', 1)[-1]:>24}" for b in bins))
total = [0] * len(bins)
for name, args in ASKS.items():
    line, first = f'{name:28}', None
    for i, b in enumerate(bins):
        r = [once(b, args)]
        r += [once(b, args) for _ in range(2 if r[0][1] < 5 else 0)]
        first = first or r[0][3]
        total[i] += min(x[0] for x in r)
        line += f"{min(x[0] for x in r):8.1f} {min(x[1] for x in r):6.2f} {min(x[2] for x in r):5.0f}" + (' !!' if r[0][3] != first else '   ')
    print(line, flush=True)
print(f"{'all':28}" + ''.join(f'{t:8.1f}' + ' ' * 16 for t in total) + '   (!! = another answer)')
