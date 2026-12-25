"""score_dispatch.py TRUTH PAIRS [show N]: how the methods that Aperture says can
run in place of another compare with those of the compiler."""
import sys, random
rows = lambda p: [l.rstrip('\n') for l in open(p) if l.strip()]
t = rows(sys.argv[1]); files = {l[1:] for l in t if l[0] == '#'}; truth = {tuple(l.split('\t')) for l in t if l[0] != '#'}
# Only functions that are definitions: one written in place is its surroundings'.
defs = {tuple(l[1:].split('\t')) for l in rows(sys.argv[2]) if l[0] == '@'}
truth = {p for p in truth if p[2:] in defs}
got = {p for p in (tuple(l.split('\t')) for l in rows(sys.argv[2]) if l[0] != '@') if p[0] in files and p[2] in files}
print(f'pairs {len(truth)}  found {len(truth & got) / max(len(truth), 1):.1%}  right {len(truth & got) / max(len(got), 1):.1%} of {len(got)}')
if len(sys.argv) > 3:
    random.seed(1); n = int(sys.argv[4])
    for name, s in [('missed', truth - got), ('wrong', got - truth)]:
        for p in random.sample(sorted(s), min(n, len(s))): print(name, *p)
