# Conformance

Microscopic programs, one for each thing Aperture has to understand, checked
against what a compiler, a module system or Git says about them. Not a test of
our own expectations: nobody writes an expected answer by hand.

```bash
cargo test --release -p aperture-conformance              # the gate, a few seconds
cargo run --release -p aperture-conformance               # the table of features, TABLE.md
cargo run --release -p aperture-conformance -- gaps rust  # what is not right yet, and what is said instead
```

## How it works

- `features.txt` lists every feature we hunt and the languages that have it. A
  feature without a case for a language stands in the table as **no case**.
- `cases/<language>/*.txt` holds the cases. The first line of each is its name,
  its feature, and any more tags:

  ```
  @ use_renamed modules.rename
  === src/lib.rs
  mod a;
  use a::greet as hello;
  pub fn go() { hello(); }
  === src/a.rs
  pub fn greet() {}
  ```

  All cases of a language are laid out as folders of one project, so that they
  are read at once. `CASE` stands for the case's name; the tag `alone` gives a
  case a project of its own. A line after `!! ` is broken code: oracles get an
  empty line there, and so say what all around it must still be.
- `oracles/` asks the authority about every name in every case:

  | Language | Oracle |
  |---|---|
  | TypeScript | the TypeScript compiler's checker and module resolution |
  | Go | `go list` and `go/types` |
  | Rust | rustdoc's links, rustc's MIR, and what rustc rejects when a definition is renamed |
  | Python | Python itself: the case is run with every name wrapped |
  | Git | `git log -L`, `git log --follow`, `git blame` |

  Three kinds of facts come about in another way. Cases of the features `flow.…`
  are run, and tell at each `sink(x)` whether `x` has what `source()` gave
  (`src/flow.rs` adds the two). Who calls what, what is unused and which files
  import each other in a circle follow from what the oracle said of every name
  (`src/derive.rs`). And what a commit did to a function is told by comparing
  its text before and after.

  All answers are kept in `expected/`, so the gate needs no compiler.
- `known/<language>.tsv` lists the gaps we know. The gate fails when anything
  else is not right, **and** when a known gap is right, so that a fix is kept.

An answer is *right*, *guess* (right, but Aperture says it is not sure),
*missing*, *wrong-guess*, or *wrong* (and said to be certain, the worst).

## Changing things

- **Every fix comes with a case.** Cut the real code that failed down to the
  fewest lines that still fail, `ask` the oracle, and see the gate fail. Then fix
  it, and see the gate pass. Never write the expected answer by hand.
- **A case was added or changed:** `cargo run --release -p aperture-conformance -- ask rust`.
  TypeScript needs `APERTURE_TEST_TYPESCRIPT` to be the folder of the
  `typescript` package, Python at least 3.14 (`PYTHON` names another one).
- **A gap was closed:** `-- accept rust`, and look at the diff of `known/`: lines
  may only go away.

Builds may differ: where the compiler finds a name here in one build and outside
the project in another, the oracle adds `either`, and an answer that Aperture
calls certain is then wrong; it must be a guess, and a guess is *right*. The
same holds for a Python import that is only tried, a method of a parameter whose
type nothing says, and wherever all that the oracle says is `maybe`. An answer `path:file` is a file
where a function was asked for, which would otherwise pass for what stands on
its first line.
