# Aperture build plan

This implements [architecture.md](architecture.md). Milestones are ordered so the assumptions most expensive to get wrong are tested first, and each one leaves something usable. A milestone is finished when its exit criteria pass, not when its code exists.

## Status

As of 2026-12-25.

| Milestone | State | Left |
|---|---|---|
| M0 foundations | done | CI; Linux |
| M1 first tool | done | from 5M lines an edit takes 119–136 ms, not under 100 |
| M2 merged views | done | `status` shows coverage, `analyze doctor` what is not understood |
| M3 dependencies and analysis | done | |
| M4 annotations | done | |
| M5 history and metrics | done | |
| M6 TypeScript depth | done | 7.1 untested |
| M7 plugins | done | |
| M8 stack-graphs | trial done | keep as an option, do not fork |
| M9 review and team questions (new) | done | risk scores checked on nine projects, one each in Python and Go |
| M10 everything made of parts (new) | done | |
| M11 the wish list (new) | done | shared constants (20) and casts (22) missed their gates and are not shipped; see [what became of it](design-wishlist.md#what-became-of-it) |

**Gates.** Ladybug's FTS cannot ship with the binary, so Tantivy is the default. Ladybug recovered from `kill -9` during writes in every attempt; fresh indexes are also built in a new file and swapped in.

**Changes from the plan.**
- Git runs through the `git` program, not `gix`: simpler, and it honours the user's configuration.
- Python and Go were added to the first languages, to keep the language port honest.
- ArcadeDB needed no change to the ports and no special case in the engine. Comparing the two stores found a bug in the *default* one: after an edit, a Rust `impl` for a type of another file was kept twice. The shared tests had made the same wrong assumption, and now cover it.
- Reviews, smells and risk scores were single blocks of code; they are now put together from registered parts, which plugins can join. Checking the scores on nine projects changed their weights and found that merge commits had been misread, and that Go closures were not seen as code when tracing bugs.
- Programs that a project names itself (plugins, its TypeScript compiler) run only after `aperture trust`. Trust covers the exact commands reviewed.
- The graph is our own mapped file and no longer in Ladybug, which had to be read into memory for every algorithm. Ladybug can still be chosen, and answers Cypher from a copy.
- One setting, `memory_mb`, replaces the limits of single parts. What does not fit goes to files.

**Next, in order of value:** Linux and CI; edits under 100 ms from 5M lines; a forge module (pull requests, owners).

## Order

```
M0 foundations ─ M1 first useful tool ─ M2 merged views ─┬─ M3 dependencies & layering ─┬─ M6 TypeScript depth
                                                         ├─ M4 annotations              ├─ M7 external plugins
                                                         └─ M5 history & metrics        └─ M8 stack-graphs trial
```

M3, M4 and M5 are independent after M2 and can run in parallel. So can M6, M7 and M8 after M3.

## M0: Foundations and gates

**Build**
- Workspace, `model`, `store-api`, `module-api`, and the `xtask` layering check in CI
- In-memory implementation of every port, plus the conformance suites
- Fixture repositories: small hand-labelled TypeScript and Rust projects with known symbols, refs and imports
- Benchmark harness with pinned open-source repos at roughly 10k, 100k and 1M lines

**Gates to settle**

| Question | If the answer is no |
|---|---|
| Can Ladybug's FTS extension ship with our binary and load offline on macOS and Linux? | Tantivy becomes the default `TextIndex` |
| Is Ladybug FTS good and fast enough on pre-split identifiers, including after updates? | Same |
| Does Ladybug recover cleanly after a kill during a write? | Always build into a new database and swap |

**Exit:** the conformance suites pass on the memory adapters, a deliberate layering violation fails CI, and every gate has a written answer.

## M1: First useful tool

A thin path through every layer, for TypeScript and Rust, using tree-sitter only.

**Build**
- Walk, hash, parse, extract, project; redb fact cache; parallel per file
- Ladybug `GraphStore` and the chosen `TextIndex`
- `outline, symbols, read, grep, search, goto, refs, imports, comments`, with `refs` marked heuristic
- Library facade, CLI with JSON and text, MCP server with the core tools
- Ownership lock and local socket

**Exit**
- Ladybug passes the same conformance suite as memory
- An agent can explore an unfamiliar repo through MCP alone
- Cold-index and no-change budgets met on the 1M-line repo
- Two agents and a CLI call can use one index at once
- A sample program embeds the library with the memory store and no C++ dependency

## M2: Merged views

The central bet of the design, so it comes before features that rely on it.

**Build**
- SCIP import, with position conversion and stale-document rejection
- Running `scip-typescript` and rust-analyzer in the background when present
- The resolver, aliases, provenance and query policies
- `status`: views present, freshness, coverage. `analyze doctor`: what could not be read, imports that lead nowhere, share of uses that are linked
- Incremental updates with export-signature cutoff; file watching

**Exit**
- On the fixtures, every symbol seen by both views merges into exactly one node, with zero false merges
- Unmerged and conflicting symbols on the real repos are measured and explained
- Deleting the graph and rebuilding it gives identical query results
- Any sequence of edits gives the same graph as a fresh index (property test)
- Single-file update budget met

## M3: Dependencies, layering and graph analysis

**Build**
- Dependency queries: direct, transitive, path between, reverse, by mechanism
- Layering rules, cycles, baseline file, layer proposals
- Analysis scheduler; centrality, impact, complexity, communities
- Report shapes; Markdown, Mermaid/DOT, SVG and SARIF renderers
- AST similarity: exact, near and pattern
- **ArcadeDB PoC**, limited to passing the conformance suite

**Exit**
- Aperture checks its own layering in CI and the `xtask` check is removed
- Complexity was added as one crate plus one registration line
- ArcadeDB passes without backend-specific branches in the engine. If the port had to change, the change is written up.

## M4: Annotations

**Build**
- Annotation log, projection, search, and joining into `outline` and `read`
- Stale and orphan detection, surviving renames
- Campaign planning ordered by centrality, resumable (uses M3's ranking when available, else reference count)

**Exit:** an agent annotates a real repo in one session and retrieves the notes in another. After a refactor, exactly the affected annotations are flagged.

## M5: History and metrics

**Build**
- Git module: symbol history, symbol blame, semantic diff
- Backfill along first-parent history, using the fact cache so unchanged blobs are never re-parsed
- tsink `MetricStore`; churn, hotspots, co-change, trends; series, heatmap and treemap output
- **DuckDB PoC** against the same conformance suite

**Exit**
- Symbol history follows a function through a rename and a file move on the fixtures
- Backfilling 1,000 commits costs far less than 1,000 full indexes; the ratio is recorded
- Both metric stores pass, and the default is chosen from measurements

## M6: TypeScript depth

**Build:** the compiler sidecar on TypeScript 7.1+, then type queries, `any` tracking, barrel resolution, unused exports and type-cost reports.

**Exit**
- Results agree with the compiler on fixtures
- A missing Node or an older TypeScript degrades to M2 behaviour with a clear message
- The sidecar crashing never damages the index

Rust depth follows the same pattern: trait implementations, `unsafe` inventory and allocation sites.

## M7: External plugins

**Build:** the stdio protocol, a manifest, a template, and conformance tests for plugin authors.

**Exit:** a non-Rust plugin adds an analysis that appears in the CLI and MCP. A plugin that hangs or crashes is contained.

This waits until there are about six built-in analyses, so the published contract reflects real use.

## M8: Stack-graphs trial

**Build:** the sidecar, emitting facts for TypeScript and Python, compared with SCIP as ground truth.

**Adopt and fork if** it finds at least half of the references that heuristics miss, keeps precision above 95%, and stays within 3× the syntactic indexing time. Otherwise record the results and stop. If adopted, the first job is porting to current tree-sitter, and the next is Rust or Go rules.

## Working rules

- **Ports change only with evidence** from a second implementation.
- **Extractor changes bump the extractor version**, which invalidates exactly the affected cache entries.
- **Golden JSON tests** cover every command, so output changes are deliberate.
- **Benchmarks run in CI**, and a regression over 10% against a budget fails.
- **No feature may use `GraphStore::raw`.**

## First pieces of work

1. Workspace, `model`, and the layering check
2. Storage ports, memory adapters, conformance suites
3. Ladybug FTS gate (parallel with 2)
4. Fixtures and benchmark harness (parallel with 2)
5. Tree-sitter extraction for Rust, then TypeScript
6. Ladybug adapter
7. `outline` through library, CLI and MCP; then the remaining commands

## Open choices

| Choice | Assumed |
|---|---|
| First languages | TypeScript and Rust; Rust lets Aperture analyze itself |
| Multiple repos in one index | The model supports it from the start; the interface comes after M3 |
| Annotations committed to Git | Yes by default, with a local-only option |
| License | Undecided. The dependencies checked are MIT or Apache-2.0 |
| Published name | `aperture` is taken on crates.io by a camera library; this only matters if you publish |
