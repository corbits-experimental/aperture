# Questions for agents

Two sets of 20 questions about a large TypeScript project (corbits-builder at
the commit named in `head_sha`), from "where is this defined" to questions about
history, call paths and unused code. The answers were worked out without
Aperture, with the TypeScript compiler, git and by reading the source.

The files are suites for Corbits Evals (`ceval run evals/large-project-2.json
--cmd …`). They have not been run with it yet.

- `large-project-1`: the five faults it uncovered are fixed, and the fixes were
  tried on it, so it only guards against their return.
- `large-project-2`: asked after those fixes. Its results are the fair ones.
  Five questions were worded more exactly afterwards, because agents read them
  in several fair ways.

Answers are compared exactly.

Queries that agents wrote and Aperture refused are in
`crates/query/tests/wishes.txt`.

# Other measures

- `finding/`: 60 questions in users' words, and the commands that answer them.
  Does someone who has only the question find the command? `bench.py` lets a
  model try commands and read what they print, and grades the one it settles on;
  `--commands FILE` grades choices made elsewhere. The project is a clone of
  react-ui with a branch `before`; elsewhere the names in the questions have to
  be changed. The questions were worded by a model that did not know the tool.
  Tune on `dev` only; of `held` look at the totals. `agent.py` asks real Claude
  Code sessions instead, in a clone, with the skill, without it, or with one
  sentence in its place (`--told`); `--quick` ends each session at the first
  right command, which is enough to try a wording.
- `language/`: 75 questions in plain words, and the queries that answer them.
  `bench.py` asks a model behind an OpenAI-style server, tells it what Aperture
  answered and lets it try again; `--answers FILE` grades queries written
  elsewhere. `--skill FILE` gives the model the skill instead of the page, and
  `--claude MODEL` asks a model through Claude Code. Tune on `dev.txt` only; of `held.txt` look at the totals.
  `fresh.py` writes new questions about any public project. `session.py` asks
  whole Claude Code sessions, with Aperture and without, and has a judge that
  has no Aperture check both answers against the code.
- `references/truth_surface*`: what a package makes public, according to the
  compiler, `go doc`, Python itself or rustdoc.
- `speed.py PROJECT BINARY…`: instructions, time and peak memory of builds on
  the same questions. `!!` marks an answer that differs from the first build's.
- `whole/`: questions that one search or one file cannot answer: everything that
  reaches a function, the tests that run it, what fits an interface, exports
  that nothing uses, circles of imports, what a version removed, moved or let
  grow. No answer is written by hand or judged by a model. `facts.go` and
  `facts.cjs` print what Go's type checker and the TypeScript compiler know of a
  project, for two versions of it. `questions.py` derives questions and answers
  from that and from Git, and keeps a question only if every fair way to read it
  has the same answer. Without the packages of others the type checker cannot
  tell what some calls lead to: it lists their names, and no question is asked
  whose answer one of them could change. `run.py` asks Claude Code sessions with Aperture and
  without, and compares the lists. Any project of these languages will do, and
  its packages need not be installed. The kinds were tuned on hugo and eslint;
  prometheus and supabase are held out, so look at their totals only.

      go run evals/whole/facts.go HUGO > now.json
      go run evals/whole/facts.go HUGO_AT_V0.150.0 > old.json
      python3 evals/whole/questions.py HUGO now.json old.json v0.150.0 --lang go > hugo.jsonl
      python3 evals/whole/run.py hugo.jsonl --project HUGO --bin target/release/aperture \
        --skill skills/aperture/SKILL.md --model haiku --print
