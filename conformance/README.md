# Conformance

These tests check Aperture against tiny programs, one for each thing it has to
understand. The expected answers come from a compiler, a module system or Git.
Never write one by hand.

```bash
cargo test --release -p aperture-conformance              # the gate, a few seconds
cargo run --release -p aperture-conformance               # writes the table of features, TABLE.md
cargo run --release -p aperture-conformance -- gaps rust  # lists what is not right yet
```

## Fix a fault

1. Cut the real code that failed down to the fewest lines that still fail, and
   add them as a case.
2. Ask the oracle, which is the compiler or tool that knows the answer:
   `cargo run --release -p aperture-conformance -- ask rust`.
3. Run the gate and see it fail. Then fix the fault and see it pass.
4. If that closed a known gap, run `-- accept rust` and look at the diff of
   `known/`: lines may only go away.

For TypeScript, set `APERTURE_TEST_TYPESCRIPT` to the folder of the `typescript`
package, and for CSS `APERTURE_TEST_LIGHTNINGCSS` to that of `lightningcss`. Python has to be 3.14 or newer; `PYTHON` chooses which one runs.

## Files

- `features.txt` lists the features and the languages that have them. The table
  shows **no case** where a language still needs one.
- `cases/<language>/*.txt` contains the cases. The first line gives the name, the
  feature and any tags:

  ```
  @ use_renamed modules.rename
  === src/lib.rs
  mod a;
  use a::greet as hello;
  pub fn go() { hello(); }
  === src/a.rs
  pub fn greet() {}
  ```

  All cases of a language are folders of one project, because reading them
  together is faster. `CASE` stands for the case's name, and the tag `alone`
  gives a case a separate project. Start a line with `!! ` to mark broken code;
  oracles see an empty line there.
- `oracles/` asks about every name in every case:

  | Language | Oracle |
  |---|---|
  | TypeScript | the TypeScript compiler's checker and module resolution |
  | Go | `go list` and `go/types` |
  | Rust | rustdoc's links, rustc's MIR, and what rustc rejects when a definition is renamed |
  | Python | Python itself, running the case with every name wrapped |
  | CSS | Lightning CSS, and Node, which runs the scripts and notes the classes they ask for |
  | Git | `git log -L`, `git log --follow`, `git blame` |

  Data flow cases (`flow.…`) are run to see which values arrive (`src/flow.rs`).
  Callers, unused code and import cycles are derived from what the oracle said
  about each name (`src/derive.rs`).
- `expected/` contains the oracles' answers, so the gate needs no compiler.
- `known/<language>.tsv` lists the known gaps. The gate fails if anything else is
  not right, **and** if a known gap has become right, so that no fix is lost.

## Results

| Result | Meaning |
|---|---|
| *right* | correct |
| *guess* | correct, but Aperture says that it isn't sure |
| *missing* | no answer |
| *wrong-guess* | wrong, and Aperture says that it isn't sure |
| *wrong* | wrong but given as certain, which is the worst |

Sometimes even the oracle can't be certain, for example when a name leads to
different places in two builds. It then answers `either` or `maybe`, and only a
guess counts as *right*.
