"""What Git says about the cases: git.py PROJECT, whose folders are cases that
were committed one after another. `touched` and `asked` are the commits that
`git log -L` finds for the lines of a function, `file` those of `git log
--follow`, `blame` the authors of its lines. Functions are found by Python's
parser, or in the other languages by the braces, which the cases keep simple."""
import ast, os, re, subprocess, sys, collections
root = sys.argv[1]
def git(*a):
    return subprocess.run(['git', *a], cwd=root, check=True, capture_output=True, text=True, env=os.environ | {'GIT_CONFIG_GLOBAL': '/dev/null', 'GIT_CONFIG_SYSTEM': '/dev/null'}).stdout
def functions(p):
    t = open(os.path.join(root, p)).read()
    if p.endswith('.py'):
        for n in ast.walk(ast.parse(t)):
            if isinstance(n, ast.FunctionDef): yield n.name, min([n.lineno] + [d.lineno for d in n.decorator_list]), n.end_lineno
        return
    l = t.split('\n')
    for i, x in enumerate(l):
        m = re.search(r'\b(?:function|func|fn)\s+(?:\([^)]*\)\s*)?(\w+)', x)
        if m: yield m[1], i + 1, i + 1 if x.rstrip().endswith('}') else next(j + 1 for j in range(i + 1, len(l)) if l[j].rstrip() == re.match(r'\s*', x)[0] + '}')
def subjects(s): return {l[5:].replace(' ', '_') for l in s.split('\n') if l.startswith('@@S: ' + c + '/')}   # `--follow` takes equal files of other cases for copies
def say(sure, maybe): return ' '.join(sorted(sure) + ['maybe=' + x for x in sorted(maybe - sure)])
for p in git('ls-files').split():
    c = p.split('/')[0]
    # What else had this path before; and commits that only moved the file.
    print(c, 'file', p, '-', say(subjects(git('log', '--follow', '--format=@@S: %s', '--', p)), subjects(git('log', '--format=@@S: %s', '--', p))), sep='\t')
    moved = subjects(git('log', '--follow', '-M', '--diff-filter=R', '--format=@@S: %s', '--', p))
    for name, a, b in functions(p):
        # `-L` ends where the function was last added: what added or took away one of that name before may be told, too.
        before = subjects(git('log', '--format=@@S: %s', '--pickaxe-regex', '-S', r'(function|def|fn|func) (.*[^A-Za-z0-9_])?' + name + r'\(', '--', p))
        s = say(subjects(git('log', '-M', '--format=@@S: %s', f'-L{a},{b}:{p}')), moved | before)
        for f in ('touched', 'asked'): print(c, f, f'{p}:{name}', name, s, sep='\t')
        who = collections.Counter(l[7:] for l in git('blame', '--line-porcelain', f'-L{a},{b}', '--', p).split('\n') if l.startswith('author '))
        print(c, 'blame', f'{p}:{name}', name, ' '.join(sorted(f'{w}={n}' for w, n in who.items())), sep='\t')
