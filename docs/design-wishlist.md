# Design: answering the wish list

After a large refactor in TypeScript and Rust, a user sent 30 wishes for Aperture. This page records what we built for them, and why. It was finished on 25 December 2026.

## What became of it

| Part | Outcome |
|---|---|
| Names, catalogue, search, hints, `ask` in MCP | built |
| One dependence graph, connections, cuts, budgets | built |
| Public surface | built. Against the compiler's own list of exports, 98.9 to 99.9% for TypeScript in three projects. For Rust, 73 to 99% of the names we call public are, and 88 to 100% of the public ones are found; macros are the weak spot |
| Coverage, with unknown as a value | built. Checked with Node's and lcov files only, not with c8, cargo-llvm-cov or coverage.py |
| Comparing with an old version, new sections of `review` | built |
| Lost behaviour | built. 94 to 99% of injected losses are found, against a gate of 85%. **The other gate may not be met:** we allowed at most 1 warning in 100 changed functions, and got 0.8 and 0.7 on the two halves but 1.5 on 557 further commits |
| `resource-leaks`, `stale-abort-check` | built, off in `review`. The first versions were mostly wrong on real projects and were replaced |
| Compiler questions for whole folders, floating promises, constant parameters | built |
| Slow queries, index outside the project | built |
| Calls inside macros (part of wish 10) | open: only partly seen |
| Import cycles that no import supports (wish 3) | not reported on our cases; the user still has to rerun theirs |
| Shared constants (wish 20), casts (wish 22) | tried, not shipped |

**Finding the right command.** On 30 held-out questions in users' words, Haiku found it for 23 before the redesign and 28 after, and a 9B model for 5 and then 10. Three of the 30 had no answer before. On the other 27, Haiku went from 23 to 25, which may be chance. This was one run each; see [evals/finding](../evals/finding).

## Principles

1. **One way for each thing.** A named command answers one step from one thing (`refs`, `callers`, `deps`). `ask` is for conditions and for relating several things.
2. **The language hardly grows.** New questions get a property, not a new clause or verb.
3. **One dependence graph** for everything that speaks of dependence.
4. **Any query can be a budget**, with `at_most`.
5. **One old version for each request.** Every section of `review` reads the same one.
6. **Only absolute measures are compared between versions.** A rank inside one version can't say whether another is better.
7. **Unknown is a third answer.** Without an entry point or coverage for a file, Aperture says so instead of guessing yes or no.

## Decisions worth knowing

- **Both versions get the same settings and precision.** Otherwise a changed setting would look like a changed program. If only the new version has a compiler index, both are compared by syntax, and the report says so.
- **There is no single quality score**, although the wish asked for one. No weighting for "better" has been validated, and one number hides what got worse. `measures` shows several instead.
- **A budget reports only what got worse.** Only certain rows can break it: `5 found, possibly 7` over a limit of 5 is a note.
- **`cycles` leaves out test code and Rust's `mod x;` by default** and prints how many it left out. `tests=true` and `nested=true` bring them back.
- **A failed command is treated as a search.** An unknown name gets the nearest entries, but Aperture never runs something else instead.
- **A stopped query gives no partial rows** if it uses `not` or `count`, because part of such an answer is wrong.
- **Hints appear at most once per answer**, and only when a fact in that answer calls for one.

## Tried and not shipped

- **The same decision in different words (wish 20).** We ranked pairs of functions by the rare constants they share. In none of three projects did half of the first 20 pairs deserve a merge. The top pairs belonged together but did different work, such as a parser and its printer.
- **Casts that are not needed (wish 22).** We removed casts and asked the compiler again. On two projects 24 of 144 and 60 of 161 could go, against 3 and 15 found by the linter. But more than half of those hide an `any` or `unknown`, as in `JSON.parse(x) as Config`, where removing the cast loses the check. That leaves 11 and 16, and the linter finds most of what is worth it in a fraction of the time. You can list its SARIF file under `reports`.
