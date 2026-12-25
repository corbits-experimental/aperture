"""What really arrives: runs the programs in `../cases` and writes `truth.txt`.

    python3 run.py LANGUAGE [CASE…]

With cases it only prints. `lab.*` has the `source()` that gives a marked value
and the `sink()` that says if it came. Needs node, python3, go or rustc.
"""
import concurrent.futures, os, shutil, subprocess, sys, tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
RUN = {
    'typescript': ('ts', 'node --experimental-strip-types --no-warnings main.ts'),
    'python': ('py', 'python3 main.py'),
    'go': ('go', 'go run .'),
    'rust': ('rs', 'rustc --edition 2021 -A warnings -o m main.rs && ./m'),
}
end, command = RUN[sys.argv[1]]
cases = os.path.join(HERE, '..', 'cases', sys.argv[1])

def one(case):
    with tempfile.TemporaryDirectory() as t:
        shutil.copytree(os.path.join(cases, case), t, dirs_exist_ok=True)
        shutil.copy(os.path.join(HERE, 'lab.' + end), t)
        if end == 'go':
            with open(os.path.join(t, 'go.mod'), 'w') as f: f.write('module lab\ngo 1.20\n')
        try: r = subprocess.run(command, shell=True, cwd=t, env={**os.environ, 'PYTHONDONTWRITEBYTECODE': '1'}, capture_output=True, text=True, timeout=60)
        except subprocess.TimeoutExpired: return case, {}, 'took too long'
    came = {}
    for line in r.stdout.splitlines():
        said, _, sink = line.partition(' ')
        if said in ('YES', 'NO'): came[sink] = came.get(sink, False) or said == 'YES'
    return case, came, r.stderr[-1500:] if r.returncode else ''

todo = sys.argv[2:] or sorted(c for c in os.listdir(cases) if os.path.isdir(os.path.join(cases, c)))
lines, failed = [], False
with concurrent.futures.ThreadPoolExecutor(3) as pool:
    for case, came, error in pool.map(one, todo):
        if error: failed = True; print(f'{case}: FAILED\n{error}', file=sys.stderr)
        lines += [f"{case} {sink} {'yes' if y else 'no'}" for sink, y in came.items()]
if failed: sys.exit(1)
if sys.argv[2:]: print('\n'.join(lines))
else:
    with open(os.path.join(cases, 'truth.txt'), 'w') as f: f.write('\n'.join(lines) + '\n')
    print(f'{len(todo)} cases, {len(lines)} sinks')
