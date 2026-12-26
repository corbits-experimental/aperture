# Design: answering the wish list

**Status: built, 25 December 2026**, except for what the next part names. The rest of this page is the design as it was agreed on, so it says "today" of the tool before it.

## What became of it

| Part | Outcome |
|---|---|
| Names, catalogue, search, hints, `ask` in MCP | built |
| One dependence graph, connections, cuts, budgets | built |
| Unknown as a value, public surface, coverage | built. Against the compiler's own list of exports: 98.9 to 99.9% for TypeScript in three projects; for Rust, 73 to 99% of the names we call public are, and 88 to 100% of the public ones are found, weakest where macros make them. Coverage was checked with Node's and lcov files only, not with c8, cargo-llvm-cov or coverage.py |
| An old version, before and after, sections of `review` | built; the limit is called `version_files` |
| Lost behaviour | built. 94 to 99% of injected losses are found, against a gate of 85%. **The other gate is not surely met:** at most 1 warning in 100 changed functions was allowed; it is 0.8 and 0.7 on the two halves, but 1.5 on 557 further commits |
| `resource-leaks`, `stale-abort-check` | built, off in `review`. The first versions failed on real projects: most of what they said was wrong. The rules here are those first versions; `--help` prints the present ones |
| Compiler questions for whole folders, floating promises, constant parameters | built |
| Slow queries, index outside the project | built |
| Shared constants (20), casts (22) | tried, not shipped |
| The second benchmark, in users' words | done ([evals/finding](../evals/finding)). On the 30 held-out questions the right command was found for 23 before the redesign and 28 now by Haiku, and for 5 and 10 by a 9B model. Three of the 30 have an answer only now; on the other 27 it is 23 and 25 for Haiku, which may be chance, and 5 and 10 for the 9B model. One run each. The language score was 57% at the first try and 73% after messages for the 9B model, and 80% for Haiku |

This answers the 30 wishes from the TypeScript and Rust refactor, and the question behind wish 30: how do people and agents find what is already there?

**How it was vetted.** Three designs were written independently, from three starting points: the core of the tool, the evidence in the report, and an agent's day. Three judges scored them for language, feasibility and use. The best parts were merged, and two critics then tried to break the result by running it. They found 27 problems, all of which are worked in below. Several were wrong answers in the tool as it is; those are fixed already. Every query printed here without the word *proposed* was run on the present build.

## The shape

There is no new top-level command. Each kind of question has one place to go:

| Question | Place | Wishes |
|---|---|---|
| What did my change do? | `review [REV]` | 6, 8, 9, 11, 12, 15, 16 |
| How is A tied to B? | `deps A [B]` | 7, 13 |
| Which code is like this? | `ask '…'` | 17, 18, 20, 23, 24 |
| What ranks worst, what breaks a rule? | `analyze NAME [SUBJECT]` | 6, 7, 9, 14, 17–19, 21 |
| What does only the compiler know? | `lang typescript …` | 26 |

Seven principles decide the details:

1. **One way for each thing.** A named command answers one step from one thing (`refs`, `callers`, `deps`). `ask` is for conditions and for relating several things.
2. **The language hardly grows.** It gains two properties, `public` and `coverage`, and the quoted address `path#name`. `risk` on a function goes, because it only repeats the score of the file.
3. **One dependence graph** for everything that speaks of dependence.
4. **Any query can be a budget**, through one key, `at_most`.
5. **One old version for each request.** Every section of `review` reads the same one.
6. **Only absolute measures are compared between versions.** A rank inside one version cannot say whether another is better.
7. **Unknown is a third answer.** No entry point found, no coverage for this file, or a caller that may exist is never turned into yes or no.

New parts plug in where parts plug in today: an `Analysis` with `part_of`, a `Supplier` of words, a method on a language port, or a text file for a ready-made query. There is one new small trait, for before/after numbers, shaped like the risk signals.

## Done already

These were wrong answers or gaps, not design questions, so they are fixed on this branch.

| Wish | Now |
|---|---|
| 1 Two packages of one name | The nearest workspace package wins; what stays unclear is shown by `status` |
| 2 Default in destructuring | Counts as a use |
| 3 Circles no import supports | Not reported on our cases; the reporter's own case has to be rerun by them |
| 4 Patterns that match nothing | `matches!`, `switch` and `impl … for` match. A valid pattern without a hit says how it was read |
| 5 `WEIGH` lines | Gone |
| 10 More kinds of calls | Closures in tables, and calls through interfaces and trait objects, marked `possibly`. **Calls inside macros are only partly seen; that part of the wish stays open** |
| 11 Moves in `gone since`, `new since` | Followed |
| 12 Old values | `cognitive`, `nesting`, `lines` and `parameters` |
| 29 What the indexer skipped | `status` names it; `import --prefix` exists |

The critics' findings, also fixed:

- `x.function = y.function` compared names, so code in two functions called `same` counted as being in the same function. It now compares the function, also in `group by`.
- `analyze cycles path=DIR` left out circles that also run through other directories.
- A path that does not exist gave an empty, reassuring answer. It is now an error.
- In patterns, `'abort'` and `"abort"` are equal, and `$S.aborted` also finds `signal?.aborted`.
- `--check` fails on warnings and errors, never on notes, whatever the shape of the report.

## What did my change do? `review`

### One old version for each request (basis for 15, 16, 8) · M

Today every question about an old version indexes it again. The old index becomes a value that lives as long as the request, and on a server until the index changes. Analyses reach it with `cx.before(|old| …)`.

- **The same settings on both sides.** The old project gets the present `[defaults]`, `[[layer]]` and `[models]`. It does not get anything that runs programs or picks stores. Today it gets only limits, ignores and tests, so a changed setting would look like a changed program.
- **The same precision on both sides.** The old version has no compiler index. When the present one has, the comparison uses the syntactic links of both, and says so once. The graph needs a view for this, which does not exist yet.
- **A limit, `before_files`.** Above it, only changed files are compared, and the page says what was left out.

*Test:* a revision against itself gives no rows, also with a compiler index imported and with changed settings. Numbers for `main` equal those of a checkout of `main`.

### One page comparing two versions (15) · M

*Proposed:*
```
Before and after                          main     now
lines in functions above 20 (cyclomatic)   18%      6%
functions above 15 (cognitive)              32       4
total cognitive complexity                6120    5480
files in circles (largest)                  24       8
copied functions                            14       9
public names                               212     212
```
Below the table come new sections: functions that got harder or easier, imports that came and went, files whose reach grew with the import that caused it, and copies removed. Empty sections share one line.

- Each row comes from a small port, `ProjectMeasure {id, label, better, value(cx)}`. Complexity, structure, similarity and the public surface each bring theirs, and a plug-in can add one.
- An import is named as the cause only if removing it alone undoes the growth. Otherwise the page says `several imports together` and lists them.
- `review --only PART` takes a part at any depth, so `--only new-copies` works. A function is listed once, even if it also crosses a threshold.

*Test:* A..B mirrors B..A. A commit that only moves files gives rows only for imports.

### A score that ignores history (6) · S

`risk` opens with the question it answers: *Where are bugs likely next? Files are ranked against each other, so do not compare it between versions.*

"Is this better than before?" is answered by a **risk profile**: the share of lines in functions of cyclomatic complexity up to 10, 20, 50 and above, as in the SIG maintainability model. Beside it stand the number of functions above 15 in cognitive complexity, and the total. The bands can be set.

**This departs from the wish, which asks for one score.** No weighting for "better" has been validated, and a single number hides what got worse.

### What a package makes public (8) · M to L

*Proposed:* `find functions f where f.exported and not f.public and nothing uses f`

`exported` means the file exports it. `public` means it can be reached from an entry point of its package. A member is public if its type is and it is not private, protected or `#`. In Rust it must be `pub` or belong to an implementation of a public trait.

- Each language's resolver gains `entry_points`: `exports`, `main`, `types` and `bin` for TypeScript; library targets, `pub mod` and `pub use` for Rust; names outside `internal/` for Go; `__all__` for Python. The engine passes the answer to analyses, which cannot reach the resolvers today.
- `api-changes` compares the public names of both versions, so a file moved behind an unchanged name is no change. A new optional argument is a note; a removed or newly required one is a warning, or an error if a certain use is left behind.
- **No entry point found means unknown.** Then the report says so and lists only uses left behind.

*Test:* against the compiler's exports and rustdoc, at least 99% equal. A refactor that keeps the public surface gives no error.

### Measured coverage (9) · M

*Proposed:* `coverage = ["coverage/lcov.info"]` in `aperture.toml`. Then `untested` ranks by CRAP (complexity² × (1 − coverage)³ + complexity), with the lines not run beside it. `f.coverage` can be asked, and `review` lists changed lines that did not run.

- A file changed since the report was written is **unknown**, never 0%. Analyses need a new way to ask when a file was modified, and a report that is kept in memory is known by its content, so that a new test run replaces it.
- The language has no unknown value: today `not f.coverage < 50` would list unmeasured functions as well covered. A missing value has to make a test and its negation both *possibly* true. That is a change in the evaluator with tests of its own, and it comes first.

*Test:* reports from c8, cargo-llvm-cov and coverage.py against each tool's own numbers.

### What a rewritten function no longer does (16) · L

*Proposed:*
```
warning  await-dropped    src/save.ts:31  saveOrder no longer awaits store.put(…), and nothing takes its result
warning  catch-dropped    src/save.ts:28  an error of parse(…) was caught in saveOrder and now leaves it
note     cleanup-dropped  src/save.ts:40  lease.release() ran on every way out; not after the return in line 36
note     check-reordered  src/save.ts:29  signal.aborted was checked before open(), now after it
5 changed functions not judged: too little of the old code is left to compare.
```
Functions are paired across moves. Their calls are matched by syntax-tree differencing (GumTree). Then the two control-flow graphs are compared: is the value awaited or passed on, does the error reach a handler, does the call lie on every way out? A call that moved into a function this change added is looked up there.

**This is the most valuable new ability and the easiest to get wrong**, so it has a gate:

- The test corpus is built first: 200 each of dropped awaits, catches, clean-ups and swapped checks, and 300 real commits called refactor or rename.
- Awaits and catches ship if at least 85% are found, with at most one warning in 100 changed functions.
- Clean-up and order ship only if they pass too.

## How is A tied to B? `deps`

### One dependence graph (7) · M

Rust re-exports already lead to the file that defines the name. What still inflates circles is test code and `mod x;`. Both are left out by default, and the count of what was left out is printed; `tests=true` and `nested=true` bring them back. `cycles`, `dependencies`, `coupling`, `smells`, `architecture` and `deps` then read the same graph. Today `cycles` and `architecture` disagree about this repository, with 15 against 16.

- Two files tied only by type-only imports stay type-only, also for the uses that such an import brings. Otherwise `type_only=false` would stop working.
- `layering` keeps reading written imports, so its baselines stay valid.

**Risk:** a real circle through a definition in the parent file would be counted but not listed. The evidence is one repository, this one (16 circles become 6). Two more Rust projects must confirm it before it becomes the default.

### Open a connection (13) · M

*Proposed:*
```
aperture deps src/server src/db
src/server uses 2 files of src/db through 3 names, 4 times (1 more name is only guessed)
defined in               name         used by                  uses
src/db/client.ts:2       db.query     src/server/routes.ts:15     2
src/db/orders.ts:3       insertOrder  src/server/jobs.ts:13       1
```
With one directory it lists every part that directory uses, ranked by names and by files reached. It also prints a rule to paste. That rule contains `not f.is_test` whenever the count left tests out, so rule and count agree from the first run. Imports without a use, such as re-exports, are counted apart.

*Test:* the printed rule gives the printed count, for all pairs of directories in three projects.

### Budgets (13, 14, 6) · M

*Proposed key:* `at_most`
```toml
[[rule]]
id = "node-uses-blobs"
query = 'find files h where h in "packages/blobs" and (files f where f in "packages/node" and not f.is_test) uses h'
at_most = 5
message = "node may use at most 5 files of blobs"
severity = "error"
```
Without the key nothing changes. Only certain rows can break a budget; `5 found, possibly 7` over a limit of 5 is a note.

Budgets need **an analysis of their own**, `budgets`. A review drops findings on lines the change did not touch, and the file that is newly used is one of those. `budgets` compares the count with the base and reports only a limit that is broken and got worse.

### Which import to cut (14) · M

For each circle, `analyze cycles` gains a list of its imports, ranked by the size of the largest circle left without them, with the names each one carries. Below it stands the smallest set that ends the circle, marked `proven` or `a small set, not proven smallest`.

*Proposed:* `analyze cycles without="a.rs -> b.rs"` and `analyze cycles depth=2 move="core/event.rs -> api"` answer "what if".

Single cuts come from strong bridges, in linear time. The smallest set is a minimum feedback arc set, exact up to 20 files and heuristic beyond. Imports that break a `[[layer]]` come first, and type-only ones are marked as harmless.

*Test:* against brute force on random graphs. In a fixture, delete the suggested import and index again.

## Which code is like this? `ask` and ready-made checks

### Clean-up through closures, and stale checks (17, 18) · M

Both can be asked today. These were run on the critics' examples, including the ones that broke earlier versions of them.

A listener that is never removed. On 14 functions it reports the 3 real leaks and nothing else:
```
find `$E.addEventListener($N, $F, $$$)` x
where not (x in (`$_.addEventListener($_, $_, { $$$, signal, $$$ })` or `$_.addEventListener($_, $_, { $$$, signal: $_, $$$ })`
    or `$_.addEventListener($_, $_, { $$$, once: true, $$$ })` or `$_.addEventListener("abort", $$$)`))
  and not `$E.removeEventListener($N, $F, $$$)` in (functions g where x in g)
  and not `$E.removeEventListener($N, $F, $$$)` in (types t where x in t)
  and not `$_.removeEventListener($N, $$$)` in (functions h where (functions g where x in g) calls h)
```
An abort check made stale by an `await`. It reports the 4 real cases, and is silent when a helper checks again:
```
find `$S.addEventListener("abort", $$$)` u, `await $_` a
where execution path from (`$S.aborted` or `$S.throwIfAborted()`) to a
  and execution path from a to u avoiding (`$S.aborted` or `$S.throwIfAborted()` or `$_($S)`)
  and execution path from u to exit avoiding (`$S.aborted` or `$S.throwIfAborted()`)
```
A timer that is never cleared, and a reader that is never released:
```
find `setInterval($$$)` x where not data path from x to `clearInterval($$$)`
find `$_.getReader()` r where not data path from r to (`$_.releaseLock()` or `$_.cancel($$$)`)
```
The last one still reports a function that hands the reader to its caller; it needs one more clause before it ships.

They ship as `analyze resource-leaks` and `analyze stale-abort-check`. Each is a text file with the query, and with code that must and must not be found. `analyze NAME --help` prints the query, to copy and adapt. `resource-leaks` returns one list of findings, so that a project can add it to its reviews.

They are notes, and off in `review` until they reach 90% precision on three open projects. Only small examples have been tried so far.

### Names (23, 24, 25) · S

- **`path#name` everywhere**, as the first argument of every command and inside `ask`. Text is read as an address only if what stands before the first `#` is a file of the project, because `"#secret"` already means a private member.
- **A bare first argument** fills the subject of an analysis: `analyze cycles src/db`. A slip is named: `main is a revision; cycles takes a path`. Paths typed in a subdirectory work.
- **A row always says what it is about.** `show f.cognitive` puts `f` first. `show f.path` does so too, since a path does not name a function.
- **The language of a pattern is found** from the files in scope and printed. Rules keep requiring it, so that they do not change meaning when a language is added.

### The same decision in different words (20) · later

Today one can ask who shares a constant: ``find functions f where `"E_TOO_BIG"` in f``. A ranking of functions that share several rare constants is tried outside the product first. It ships only if at least half of its first 20 pairs, in each of five projects, should be merged. No static method is known to do this reliably.

**Tried, and not shipped.** Pairs of functions were ranked by the constants they share that at most four functions have, weighted by how rare each is. In none of three projects did half of the first 20 pairs deserve a merge, so the other two were not needed. What came first was code that belongs together but does different work: a parser and its printer, the same rules in Go, Rust and TypeScript, components with the same class names.

## What only the compiler knows

- **Whole folders (26) · M.** `lang typescript any src/server` and `overloads src` take a file, directory or glob and load each `tsconfig` once. A folder then costs about one type check, not one for each file. In an untrusted project the command says what to do; today it prints an empty list.
- **Promises nobody handles (19) · S after 26.** `analyze floating-promises`, with the definition of the typescript-eslint rule of that name and tested against it. A project that already runs the linter can list its SARIF file instead.
- **Parameters that always get the same value (21) · M after 8.** `analyze constant-parameters`. It judges only functions whose callers are all known, and counts the others with the reason. It is always a note.
- **Casts that are not needed (22) · later.** Until then, the SARIF file of the typescript-eslint rule can be listed under `reports`. It covers only casts to a type that is already there, so it finds fewer than the reporter's script did. The script's own method, removing casts and asking the compiler again, follows if the difference is large. **Tried, and not shipped.** On two projects it removed 24 of 144 casts and 60 of 161 without a new error, against 3 and 15 from the linter. But more than half of those hide an `any` or `unknown`, as in `JSON.parse(x) as Config`, where removing the cast loses the check. Without them 11 and 16 are left. The linter's rule finds most of what is worth it, for a fraction of the time.

## Everyday use

- **Slow queries (27) · M.** After two seconds a terminal shows the step and how far it is, and how to narrow the query. Ctrl-C ends the work in the server too. `query_seconds` sets a limit. No time is predicted. Progress is sent only to clients that ask for it, because older ones read a single line.
- **The index outside the project (28) · M.** `[store] index = "cache"`. It takes a word and never a path, since a cloned project must not choose where to write. The lock has to move out of the index first; otherwise two processes with different settings would both own the project.

## Being found (30) · S each

The reporter found `diff`, `complexity-grew`, `new-copies` and the matrix late, although all are listed. The list is the problem: `aperture analyze` prints 1,468 lines of JSON.

1. **One catalogue.** Each analysis already has an id and a question. It gains a group, and other words for it (`circular`, `feedback arc set`). Help, lists, search, MCP and docs are made from that.
2. **`aperture` alone starts with the questions** in the table above, not with 36 commands.
3. **`aperture analyze` is a table** of name and question, in six groups. JSON comes only when asked for.
4. **A failed attempt is a search.** An unknown name, or a question such as `analyze "which import should I cut"`, answers with the nearest entries. It never runs something else instead.
5. **One next step.** At most one line after an answer, and only when a fact in that answer calls for it: after `gone since "main"`, `next: aperture diff main   shows what was moved or renamed`. A hint ships with the command it names, and the tests run every hint.
6. **MCP.** `ask` becomes a tool of its own; today the instructions name neither `ask` nor `review`.
7. **A page "after a refactor"**, in the order the reporter needed: `review main`, `diff main`, `deps A B`, `analyze cycles`, then a budget.
8. **A budget for the surface**, checked in CI: 36 commands stay 36. The list of analyses gains five entries at the top level: `connection`, `resource-leaks`, `stale-abort-check`, `constant-parameters` and `floating-promises`.

**Measured, not assumed.** There will be a second benchmark: 60 questions in users' words, half held out, answered with only `--help` and what the tool prints. A change stays if it raises the rate of right commands or saves tokens, and if the language score does not fall. The score to defend, on held-out questions after our messages, is 70% for a 9B model and 80% for Haiku at the first try.

## Order

| Step | What | Why here |
|---|---|---|
| 1 | Baseline of the second benchmark; names (23, 24, 25); opening text of `risk` | Cheap, and everything later is used through it |
| 2 | Catalogue, table, search, hints that work today; wider `--only`; ready-made checks (17, 18) | Makes what exists findable |
| 3 | One dependence graph (7), then connections (13), budgets, cuts (14) | Before/after numbers must rest on this definition |
| 4 | Unknown as a value; public surface (8); coverage (9) | Removes the two largest groups of false alarms: 289 errors and 242 functions |
| 5 | One old version, risk profile (6), sections of `review` (15) | Needs 3 and 4 |
| 6 | Lost behaviour (16), corpus first | Most valuable, hardest |
| any time | Slow queries (27), index outside the project (28), folders (26) with floating promises (19) | Independent |
| after 4 | Constant parameters (21) | Needs the public surface |
| by result | Casts (22), shared constants (20), a faster old version | Each has a gate |

**If only half is built: steps 1 to 5.** After steps 3, 4 and 6 the reporter gets a build and four checks to run, because only they can: 181 against 8 files, 289 errors, 242 functions, 24 listeners.

## Left out on purpose

- A single quality score. Use the named measures.
- A general check-then-act check. It would mostly report correct code; copy our query for your own flag.
- Predicted run times.
- Partial rows from a stopped query with `not` or `count`. Part of such an answer is a wrong answer.
- Any new clause or verb in the language.

## What is not verified

- Times and memory of new work on millions of lines are estimates.
- The ready-made queries were run on small examples, not on real projects.
- Names of published methods, the SIG bands and the linter defaults are from memory and have to be checked before they enter the documentation.
