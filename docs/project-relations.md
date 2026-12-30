# Predicates

A predicate describes a relationship or a property. The producer declares its types and supplies the evidence. Aperture makes it available to queries and project rules. The following examples work without changes to `aperture.toml`:

```sh
aperture ask 'find files f where f.parse_errors > 0 show f.path, f.parse_errors'
aperture ask 'find files f, files g where f cochanges g and f.path < g.path show f.path, g.path'
aperture ask 'find files f, files g where f reexports g'
aperture ask 'find types t, types u where t implements_trait u'
aperture analyze predicates
aperture analyze predicates history.co_change
```

The first `analyze` lists producer schemas. The second shows the keys, values, measurements, certainty and evidence for one predicate. The display limit applies after evaluation. `ask` lists the words in scope, including project aliases. An untrusted project cannot supply plugin manifests.

## Built-in evidence

| Predicate | Meaning | Historical queries |
|---|---|---|
| `syntax.parse_errors` | `file → integer` counts parser errors in the indexed source. Files without syntax facts have an unknown value. | Yes |
| `history.co_change` | `(file, file)` records an unordered pair, the number of qualifying commits, the lower bound of the likely share, and whether a dependency links the files. `cochanges` works in either direction. Evidence includes a qualifying commit ID. | Current checkout only |
| `rust.trait_impl` | `(type, type)` links a Rust receiver to a project trait through a resolved implementation. | Yes |
| `typescript.reexport` | `(file, file)` links a TypeScript or JavaScript file to a project file from which it re-exports names. | Yes |

A negative answer is about the stated domain. `nothing cochanges f` means there is no qualifying pair for `f` in the selected history. The defaults are 1,000 commits, at most 30 files per commit and at least three shared changes. The analysis excludes generated files by default. `hidden` drops pairs connected by an import or a sufficiently confident symbol use. Inspect the query notes for the scope actually used. The language predicates cover the resolved project graph; external and unresolved definitions can be missing.

## Derive a predicate with a query

```text
derive heavy = find functions f where f.complexity > 20;
find functions f where f.heavy and not tests calls+ f
```

One variable defines a boolean property. Two variables define a directed verb. Add `count` to count distinct targets per source:

```text
derive partners = count find files f, files g where f cochanges g;
find files f where f.partners > 3 show f.path, f.partners
```

A query can include up to 32 definitions including those in the project. Derived names have a 128-byte limit and a process can intern up to 16,384 distinct derived names. Each definition may reference earlier ones. Forward references and cycles fail during checking. Use file, function or type variables, each with one domain. Put revision, grouping, sorting, display and limit clauses on the consuming query. A possible link remains possible. A boolean or count that depends on uncertain matches is unknown. Zero denotes a known empty set.

For reuse in rules and across sessions, put the same definitions in `aperture.toml`:

```toml
[[relation]]
word = "accompanies"
predicate = "history.co_change"
params = { min_together = 5, hidden = true }

[[derive]]
word = "partners"
query = "find files f, files g where f accompanies g"
count = true

[[fact]]
word = "errors"
predicate = "syntax.parse_errors"
```

Aliases inherit their types from the schema. `otherwise` supplies an optional typed default for a missing property. Without a default, neither a comparison with an unknown property nor its negation is certain. A tentative value stays unknown even with a default.

## Incremental derived queries

For example, count project files that each source imports and re-exports, excluding single-line targets:

```sh
aperture ask --explain 'derive partners = count find files f, files g where f reexports g and f imports g and g.lines > 1; find files f where f.partners > 0 show f.path, f.partners'
```

The first variable identifies the **owner** of each result. In this example editing `g` can change the count for `f`. The evaluator records the edges, their certainty and the results of property tests on both sides. A negative test such as `nothing reexports f` records an empty set as a dependency. Adding the first matching edge invalidates that answer.

`--explain` reports owners reused, recomputed, removed and checked, plus the number of storage shards read and written. `owners visited` counts live owners selected for dependency comparison; `closure nodes` counts vertices submitted to the component algorithm. An owner can be checked and reused: its inputs still give the same result. A process that has the preceding graph can skip those checks for unaffected files in file queries using local properties, imports and re-exports. A restart, a missed revision or shared package imports require input validation. `materialize = false` on the `ask` analysis disables this optimization for comparison.

The evaluator tracks one or two variables over files, types or functions. It handles direct edges, property tests, existential tests, conjunctions, disjunctions and negation. For example:

```text
derive reach = count find files f, files g where f reexports+ g;
derive peers = count find files f, files g where f.lines = g.lines;
find files f where f.reach > 0 show f.path, f.reach, f.peers
```

- For transitive queries over one domain, the evaluator groups cycles into strongly connected components. Each component's fingerprint includes its members, edge certainty, target tests and downstream components. With a verified file delta, the evaluator follows reverse edges from edited endpoints. It computes components only inside that region, using the stored fingerprints of unchanged successors at the boundary. For a producer without a delta, a resident snapshot permits comparison of immediate neighborhoods first. Only changed vertices and their predecessors need new component fingerprints. This avoids storing a reachability matrix.
- Equality joins track matching target buckets, including possible matches with unknown values. File deltas update the old and new buckets and select the corresponding owners. Cartesian joins and disjunctions without a bounding edge can depend on the entire target domain. A single target edit can invalidate every owner. For an unfiltered Cartesian product, the evaluator looks up bound endpoints directly in the two domains. Counts use the target domain size. Neither operation needs to allocate every pair.
- Inputs can include graph properties, imports, calls, uses, supertypes, typed predicates and eligible earlier definitions. Current-only producers must supply or revalidate their batch before comparison. Legacy report adapters, walks with exclusions, unsupported plans and plans over the tracking budget use ordinary evaluation. Query limits still apply. An incomplete search cannot establish a negative or a zero count.

Aperture keeps up to four graph-only results with their lookup indexes in memory. Repeated queries on the same graph can skip shard reads and row reconstruction. A separate four-slot cache keeps stable owner groups across edits. For file imports and re-exports it indexes dependencies by target so an edit can locate affected sources. Bound lookups use stable owner IDs. A full scalar scan can build a compact lookup table for the current graph. Both caches use size limits and replace entries on a slot collision.

The fact store partitions results by stable owner ID. Each of 64 slots has 64 independently checked shards. Serialization starts with a 1 MiB buffer and can grow to the smaller of 8 MiB and 2% of the memory budget per shard. Oversized shards are skipped. A slot collision, damaged record or changed evaluator contract causes a miss. All changed shards for a definition commit together after evaluation. Restarts read persisted shards and rebuild the in-memory indexes. A request for every row still traverses the output. A cold cache, a missed refresh, shared package semantics or a producer without a suitable change contract can require a full input scan.

History co-change batches depend on the ordered revisions, scoped file membership per commit, resolved links, parameters and schema. A running process also reuses a file's pair counts when its sequence of partner sets is unchanged. Evidence uses the current commit IDs, even when the counts are reused.

Run the opt-in benchmark with:

```sh
cargo test --release -p aperture-lib --test compose benchmark_derived_partitions -- --ignored --nocapture
```

It generates 10,000 TypeScript files, compares all output rows with ordinary evaluation, measures seven warm runs of each mode, edits a single target and checks the result again. Timings exclude indexing. Set `APERTURE_BENCH_PAIRS=15000` for 30,000 files.

### Local release measurements

On 30,000 TypeScript files, the median of seven runs was 103.74 ms for the first materialization, 58.74 ms for ordinary evaluation, 17.07 ms for resident reuse and 33.16 ms for the first query after refresh. The previous incremental implementation measured 101.69, 63.32, 22.09 and 56.82 ms respectively. Cold times ranged from 87.53 to 130.66 ms. For a one-off query, ordinary evaluation remains cheaper in this fixture.

Every edit reused 29,999 owners, checked two, recomputed one, wrote one shard and read none. The benchmark checks these counts and compares rows to ordinary evaluation. Wall times are machine-specific observations.

For the 13 `evals/speed.py` workloads on a checkout of `9e0ed1b`, the sum of median retired instructions fell from 8.747 to 8.512 billion (five interleaved samples per binary, `RAYON_NUM_THREADS=1`). Twelve outputs matched. `directory-cycles` stopped reporting a false cycle: the dependency for a Rust trait implementation belongs to the file containing the `impl`, even when another file declares the type.

## Publish a plugin predicate

See [build_targets.py](../examples/plugins/build_targets.py). In a project with an indexed `a.py`, put `{"app":{"owner":"web","files":["a.py"]}}` in `build-targets.json` and register the plugin:

```toml
[[plugin]]
name = "build-targets"
command = ["python3", "examples/plugins/build_targets.py"]
```

After reviewing and trusting the plugin, run:

```sh
aperture --trust ask --explain 'find targets t, files f where t compiles f show t.name, t.maintainer, f.path'
```

A protocol 1 `manifest` can include a `predicates` array. For example:

```json
{
  "name": "build.inputs",
  "word": "compiles",
  "version": 1,
  "key": ["entity:targets", "file"]
}
```

`name` identifies the schema. `word` is the query spelling. Each part of the name and each word starts with a lowercase ASCII letter and uses lowercase letters, digits or underscores. Namespaces separate producers. Words must be unambiguous.

- A key contains one or two entity references. A file reference is a project-relative indexed path. `function`, `type` and `symbol` references use the 16-digit hexadecimal symbol ID. `entity:targets` defines a custom kind called `targets`. Instances are the distinct keys appearing in that domain across registered predicates. Use stable keys; the key also supplies `.name`.
- A one-part key requires `value`: `integer` (signed 64-bit), `boolean` or `text`. Two-part keys indicate membership. `symmetric = true` requires the same type at each end. Supply each unordered pair once.
- `fields` maps measurement names to scalar types, including floating-point `number`. Fields are available through raw predicate inspection. Add fields with typed `defaults` to read older rows that omit them. Change `version` for incompatible changes to identity or types.
- The host sends `op: "predicate"`, `predicate`, `version`, `params` and `data`. The existing manifest's `reads`, `needs`, parameter defaults, output cap and timeout apply. `op: "run"` continues to return a report.

Example response:

```json
{
  "batch": {
    "coverage": "complete",
    "scope": "all entries in build-targets.json",
    "rows": [
      {"key": ["app", "a.py"], "certain": true, "evidence": ["build-targets.json:app"]}
    ]
  }
}
```

By returning `complete`, a producer promises exhaustive results for every key in the declared domains under the stated predicate semantics. If a scan failed for some files or stopped at a display limit, return `partial`. Free-text scope cannot enforce that promise.

`scope`, `coverage` and each row's `certain` flag are required. `partial` and `unknown` coverage fail evaluation before a default or negation can turn missing evidence into a finding. Producers must describe their scope honestly. Identical assertions merge evidence; one certain assertion establishes the fact. Conflicting values for a key are errors. Plugins run only in the current project.

### Reusing plugin output

A trusted plugin can add this field to its manifest:

```json
{"predicate_cache": {"version": 1, "files": ["build-targets.json"]}}
```

This promises that each predicate is a deterministic function of the request and version. Read declared files from `request["inputs"]`: each value is a UTF-8 string or `null` for a missing file. The host accepts up to 128 project-relative files within the project, totaling at most 16 MiB or 2% of the memory budget, whichever is smaller. Use `files: []` for a producer that depends only on the existing request. Bump `version` when code or dependencies change the answer. For additional state, supply a reproducible revision or omit the cache contract.

For state outside the request (a build database, for example), a trusted producer can set `"revision": true` in `predicate_cache`:

1. Before each lookup the host sends the predicate request with `"op": "predicate_revision"`. Reply with `{"revision": "build-173"}`. Tokens are opaque, nonblank strings of up to 4,096 bytes. The same token must identify the same state across processes and restarts.
2. On a hit, the host uses the batch for that revision. On a miss it sends `"op": "predicate"` with `"revision": "build-173"`. Compute against that snapshot and return the revision alongside `batch`. If you cannot read the snapshot, fail the request or report the actual revision. A mismatch fails the query and nothing is cached.
3. A probe is a producer promise. It must account for **all** external inputs. If the producer has no reliable revision, omit `predicate_cache`. Such a producer runs normally. Trust is checked before both operations.

Trust is required even on a hit. Aperture loads the manifest and rebuilds the request before checking the cache. The identity covers the plugin specification, manifest, schema, parameters and full request. Only complete, schema-checked batches are stored. The local cache contains output rows and evidence, so avoid including secrets. History and plugins share 512 replaceable batch entries, each limited to 8 MiB or 2% of the memory budget. `analyze predicates` and `ask --explain` report batch reuse. `materialize = false` disables derived reuse only; producers maintain their own caches.

### Existing reports

`[[fact]]` with `analysis`, `of`, `type` and optional `field` still adapts rankings. Numbers round to whole units after conflict checking. Use an integer in `extra` or a native integer predicate for exact values; ranking scores are floating point.

`[[relation]]` can adapt a table when the producer has no schema:

```toml
[[relation]]
word = "accompanies"
analysis = "co-change"
params = { view = "pairs" }
from = "file"
source = "file"
to = "file"
target = "partner"
```

The two column names select endpoints; `from` and `to` are `file` or `function`. The `pairs` report includes both directions, and its limit counts unordered pairs. The adapter treats each row as a definite assertion. The report must declare any omissions. Legacy reports default `omitted` to zero, so an undeclared cap is undetectable. Truncated rankings and tables, malformed references and tables with a `certain` column fail. Use `derive` for query results.

## Implementation and limits

1. **Evaluation.** `Listed` and `Linked` estimate costs before execution. The planner can use existing indexes. Unknown properties propagate through the evaluator's three-valued logic.
2. **Contracts.** [The model](../crates/model/src/predicate.rs) validates schemas and batches. `Manifest.predicates` and `Analysis::produce` connect producers to the module API.
3. **Native computation.** Co-change reports and the predicate call the same calculation. Syntax properties can use a pure `FileProjection`.
4. **Vocabulary.** [The registry](../crates/query/src/vocabulary/registry.rs) maps schemas to query properties, verbs and custom entity sets. `analyze predicates` lists the available native schemas.
5. **Configuration.** Native aliases and legacy adapters enter the same registry. Reports retain their independent rendering and limits.
6. **Derivation.** [Definitions](../crates/query/src/vocabulary/derived.rs) compile against earlier vocabulary and run on graph identities before formatting. Nested definitions share intermediate results within a query. [Eligible derived results](../crates/query/src/vocabulary/incremental.rs) also persist across restarts.
7. **Persistence.** [File projections](../crates/engine/src/predicate.rs) reuse the fact store. Keys incorporate the blob, extractor, producer version, serialized schema and normalized parameters. A missing or incompatible cached value recomputes. The store publishes a completed batch in one transaction.
8. **Invalidation.** The snapshot owns a mapping from paths to content. Identical blobs with the same extractor share one computation. Editing one copy does not invalidate the others. Renames change the path binding; deletions remove it. Native language relations reuse checked batches until the graph changes. For eligible derived queries, changed inputs invalidate individual owners. History and opt-in trusted plugins use [checked producer batches](../crates/module-api/src/batch.rs).
9. **Language modules.** `LanguageModule::predicates` supplies graph computations. The facade registers only installed language modules. Answers preserve the selected edge's view, location and confidence.

The existing graph, blob-local syntax facts and compiler indexes retain their specialized storage. A predicate schema describes the logical data and never persists a query-local graph offset.
