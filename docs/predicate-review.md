# Predicate roadmap review against `e500e3f`

## Findings

| Priority | Finding and disposition |
|---|---|
| High · open | The first query after refresh remained 22.4% slower in the final comparison. Cold timing was inconclusive. The owner counters exclude manifest hashing, index serialization and checkpoint publication. No performance-parity sign-off. |
| Medium · fixed | Definition parsing and structured execution had overlapping responsibilities. [Structured parsing](../crates/query/src/vocabulary/derived/structured.rs) validates the declaration; [yielding](../crates/query/src/vocabulary/derived/yielding.rs) evaluates and projects it. The common name budget belongs to the parent module. |
| Medium · fixed | Join eligibility and dependency observation were coupled to cache I/O. [Join analysis](../crates/query/src/vocabulary/derived/join.rs) now returns observations without importing storage. [Persistence](../crates/query/src/vocabulary/derived/persistence.rs) manages stable groups and invokes the ordinary evaluator for misses. Projection recomputes evidence on replay. |
| Medium · fixed | Two cache encoders could repeat serialization as the buffer grew. The shared [codec](../crates/query/src/vocabulary/checkpoint.rs) writes once, enforces the caller's byte limit and the 8 MiB ceiling, and verifies the contract and checksum. Its fixture checks serialization count, payload compatibility, truncation, trailing data and exact budgets. |
| Medium · fixed | Registering assertion columns increased linear lookup work. [Database](../crates/query/src/relation.rs) builds its name index on demand, preserves first-registration precedence, invalidates on addition and replaces equivalent relations in place. The regression test counts name requests across 100 lookups. |
| Medium · fixed | A single provenance lookup could serialize every proof. [Assertion relations](../crates/query/src/vocabulary/records.rs) now encode the requested assertion's proof on demand. Producing the underlying assertion batch and retaining its proof graph can still cost work proportional to the batch. |

## Dependency audit

- **Layering.** Schemas and compatibility rules remain in the model. Language and history producers supply declarations. The registry consumes capabilities; the engine owns graph epochs and disk keys. Syntax lowering and historical attachment feed the ordinary query planner. Plugin trust and historical eligibility remain separate checks.
- **Single responsibility.** The new split separates declaration checking, observation, binding reuse and projection. `persistence::bindings` still coordinates dirty-owner selection, evaluator invocation, replay and publication. This is the largest remaining concentration of control flow.
- **Coupling.** Both maintenance paths use the facts interface, but obtain configuration, progress and producer manifests through `Setting`. Their cache identities differ: ordinary checkpoints bind the revision to producer versions, while structured joins fingerprint full declarations and limits. A shared envelope is safe; merging the eligibility rules would require differential coverage for both paths.
- **Composition.** Native and derived assertions share layouts, typed references and evidence. The fast path remains restricted to eligible graph-local plans. Explicit assertion scans, `as`, reference navigation and chained structured projections retain ordinary evaluation. Temporal comparisons are limited to direct scalar fields of a single current kind.

The [architecture checker](../xtask/src/predicates/boundaries.rs) now checks an ordered dependency table for derived modules as well as incremental modules, requires classification of new derived and assertion files, and restricts inline modules, wildcard imports, direct codec access and graph revision access. Fixtures exercise renamed imports, forbidden edges, table ordering and an allowed storage-to-observation edge. These checks inspect Rust syntax. They cannot prove the complete call graph through traits, generated code or arbitrary re-exports.

## Performance interpretation

The [original comparison](project-relations.md#restart-checkpoint-comparison) used three interleaved release runs per build on 30,000 TypeScript files. From `e500e3f` to the pre-review roadmap, cold rose 109.17 → 134.87 ms (+23.5%), ordinary fell 96.26 → 79.80 ms (−17.1%), resident stayed at 26.44 → 26.43 ms, and after refresh rose 45.14 → 53.80 ms (+19.2%). Cold ranges overlapped. The 13 common CLI workloads returned matching outputs and both sums rounded to 8.9 billion retired instructions.

[Graph revision verification](../crates/engine/src/file_epoch.rs) streams the saved manifest once per eligible epoch. [Owner publication](../crates/query/src/vocabulary/incremental/storage.rs) can serialize the full reverse/domain checkpoint alongside a changed result shard. Verified ordinary restarts can read up to 65 shards; structured restarts read one checkpoint and still reconstruct bindings. A count of zero owners visited measures dependency comparison only. On the 300-file separate-process fixture, unchanged restarts reused all owners; editing an intermediate edge required a full comparison and reused 299 ordinary or 298 structured owners.

The next useful measurement is bytes and time per phase for manifest verification, index encoding and publication. Preserve exact revision matching and fallback on missing or corrupt cache data. Full scalability parity with Glean remains untested.
## Matched review measurements

After the reboot, the saved pre-review roadmap binary and final release test binary ran serially at background priority with one Rayon thread, in the order before / after / after / before / before / after. Each run recreated the 30,000-file fixture. Medians across three runs per binary:

| Phase | Before review | After review | Change |
|---|---:|---:|---:|
| Cold | 422.28 ms | 344.48 ms | −18.4% |
| Ordinary | 322.31 ms | 231.96 ms | −28.0% |
| Resident | 98.08 ms | 80.79 ms | −17.6% |
| First query after refresh | 244.25 ms | 180.26 ms | −26.2% |
| Whole-process retired instructions | 88.969 billion | 86.315 billion | −3.0% |

All six runs matched ordinary evaluation before and after the edit. Each edit reused 29,999 owners, checked and visited two, recomputed one, wrote one result shard and read none. Instruction counts from macOS `time -l` include fixture creation, indexing and all queries. Timing excludes indexing. Cold times ranged from 406 to 448 ms before and 277 to 408 ms after. The review edits were tested together; individual contributions are unknown.

## Final comparison with `e500e3f`

Seven interleaved runs per build used the same release benchmark, 30,000 TypeScript files, one Rayon thread and background priority. Each run checked results against ordinary evaluation. All 14 runs reused 29,999 owners after the edit, visited two, recomputed one and wrote one result shard.

| Median | `e500e3f` | Final | Change |
|---|---:|---:|---:|
| Cold | 339.71 ms | 333.49 ms | −1.8% |
| Ordinary | 249.39 ms | 215.67 ms | −13.5% |
| Resident | 84.88 ms | 70.09 ms | −17.4% |
| First query after refresh | 173.30 ms | 212.15 ms | +22.4% |
| Whole-process retired instructions | 88.184 billion | 86.850 billion | −1.5% |

The first three runs per build showed a 39% cold slowdown. Four further runs per build changed the cold median substantially. All samples are included, including a 1.38 s baseline outlier. Cold ranges were 230–1,380 ms and 272–455 ms, respectively. The first query after refresh remained slower in both comparisons (ranges 114–206 ms and 170–238 ms). This is an open cost of the new implementation. Exact attribution requires separate measurements of revision verification, dependency serialization and publication. The whole-process counter includes setup, indexing and all queries and cannot establish parity for that phase.

## Verification and limits

- `cargo test --locked -j1 --workspace --no-fail-fast`: 494 passed, one failed, one ignored. All six conformance tests and the DuckDB target passed. Cargo warned about the pre-existing `tree` example name shared by `aperture-lib` and `aperture-flow`.
- The failing fixture expected a version bump to permit a scalar property with additional identity fields. The corrected test verifies that this stays invalid and that migration to a relation succeeds with a version bump. All 16 `aperture-model` library tests passed on rerun. No production code changed after the workspace run. This gives 495 passing tests across the workspace run and targeted rerun. The ignored benchmark was exercised separately.
- Serial release verification: 115 passed across `aperture-query` and eight `aperture-lib` integration suites. Earlier checks covered CLI layering and directory cycles, plugin trust, history and clean rebuilds.
- Eight xtask tests passed. `cargo xtask layers` passed across 60 crates, new Rust files passed formatting checks and `git diff --check` passed.
