# Evals

Most of these measure whether an agent answers better with Aperture. Sets with a
held-out part are only fair if you tune on the other part and look at nothing but
the totals of the held-out one.

## Whole codebases: `whole/`

These questions need more than one search or file: everything that reaches a
function, the tests that run it, what implements an interface, exports that
nothing uses, or what a version removed, moved or let grow. The answers come from
Go's type checker, the TypeScript compiler and Git, and no model judges them.

```bash
go run evals/whole/facts.go HUGO > now.json
go run evals/whole/facts.go HUGO_AT_V0.150.0 > old.json
python3 evals/whole/questions.py HUGO now.json old.json v0.150.0 --lang go > hugo.jsonl
python3 evals/whole/run.py hugo.jsonl --project HUGO --bin target/release/aperture \
  --skill skills/aperture/SKILL.md --model haiku --print
```

`facts.go` and `facts.cjs` print what the compiler knows about any Go or
TypeScript project; its packages need not be installed. `questions.py` keeps a
question only if every fair way to read it has the same answer, and if no call
that the compiler couldn't resolve might change it. `run.py` asks Claude Code
sessions with and without Aperture, and compares their lists.

The questions were tuned on hugo and eslint. Prometheus and supabase are held out.

## Finding the right command: `finding/`

There are 60 questions in users' words, with the commands that answer them. A
model that didn't know the tool worded them. `bench.py` grades the command that a
model settles on, or one chosen elsewhere (`--commands FILE`). `agent.py` asks
Claude Code sessions, and `--quick` ends each at the first right command. The
project is a clone of react-ui with a branch `before`. `held` is held out.

## Query language: `language/`

There are 75 questions in plain words, with the queries that answer them.
`bench.py` asks a model behind an OpenAI-style server, or Claude Code with
`--claude MODEL`, and lets it try again after an error. `--skill FILE` gives it
the skill instead of the language page. `fresh.py` writes new questions about any
public project, and `session.py` compares sessions with and without Aperture.
`held.txt` is held out.

## Others

- `large-project-1.json` and `large-project-2.json` contain 20 questions each
  about corbits-builder, at the commit in `head_sha`. They are suites for Corbits
  Evals (`ceval run evals/large-project-2.json --cmd …`), but haven't been run
  with it yet. The first set only guards against old faults, because the fixes
  were tried on it. In the second, five questions were reworded afterwards
  because agents read them in several fair ways.
- `references/truth_surface*` print what a package makes public, according to the
  compiler, `go doc`, Python or rustdoc.
- `speed.py PROJECT BINARY…` compares instructions, time and peak memory of
  builds. `!!` marks an answer that differs from the first build's.

Queries that agents wrote and Aperture refused are in
`crates/query/tests/wishes.txt`.
