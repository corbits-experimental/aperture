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

- `language/`: 75 questions in plain words, and the queries that answer them.
  `bench.py` asks a model behind an OpenAI-style server, tells it what Aperture
  answered and lets it try again; `--answers FILE` grades queries written
  elsewhere. Tune on `dev.txt` only; of `held.txt` look at the totals.
- `references/truth_surface*`: what a package makes public, according to the
  compiler, `go doc`, Python itself or rustdoc.
- `speed.py PROJECT BINARY…`: instructions, time and peak memory of builds on
  the same questions. `!!` marks an answer that differs from the first build's.
