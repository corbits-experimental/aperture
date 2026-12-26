# Aperture architecture

Aperture is an embeddable Rust library that indexes code and answers questions about it for agents. The CLI and MCP server are thin clients of that library.

The build order is in [build-plan.md](build-plan.md). Statements marked **[tested]** were measured from 2026-12-23 to 25 (Apple M3 Max); the numbers are in [Evidence](#evidence). What is built, and what is not, is listed in [Status](build-plan.md#status).

## Decisions

| # | Decision | Reason |
|---|---|---|
| 1 | Every indexer emits **facts** anchored to `(blob hash, byte range)`. A resolver merges them into canonical symbols. | This is how AST, SCIP and stack-graph views are recognized as the same code. |
| 2 | The graph database is a **rebuildable projection**, never the source of truth. | Backends can be swapped, and an upgrade that breaks the format costs a rebuild, not data. |
| 3 | Storage is several small ports, not one "database" trait. | Graph, text, metrics, facts and annotations have different access patterns and will have different backends. |
| 4 | Graph algorithms run on our own graph, a flat file that is mapped into memory and used as it lies. | Results are identical on every backend. Opening it takes no time and no memory of ours, however large it is; the system brings in the parts that are read and drops them when memory is short. |
| 5 | One process owns an index. Others talk to it over a local socket. | Ladybug permits one read-write process *or* several read-only ones. |
| 6 | Analyses return typed **reports**. Renderers turn reports into JSON, text, SVG and so on. | Any analysis works with any suitable output. |
| 7 | Layering is enforced by CI from the first commit. | It is a top requirement, and it decays quickly when it is only a convention. |
| 8 | Stack-graphs runs as a separate program. | It cannot link into the same binary as current tree-sitter **[tested]**. |

## Layers

```
L8  cli          aperture-code
L7  mcp          aperture-mcp
L6  service      one request format; one owner per index, shared over a socket
L5  facade       aperture-lib          composition only: picks modules, wires them
L4  joins        query-flow            one module out of two others; only the facade uses it
    engine       ingest · resolve · query · analysis scheduler
L3  modules      store/*   vcs/*   view/*   lang/*   analysis/*   query   render   plugin-host   watch
L2  core         aperture-core         abilities that tools are built from; knows no tool
                 aperture-flow         where values go and what guards a call, inside one file
L1  ports        aperture-store-api    aperture-module-api
                 helpers: syntax-kit (tree walking), sidecar (running other programs)
L0  model        aperture-model        ids, spans, facts, reports; no I/O
```

Dependency rules:

1. A crate may depend only on lower layers. In addition, **the engine (L4) may not depend on modules (L3) or core (L2)**, even though they sit below it. It sees only L0 and L1.
2. Modules never depend on each other. If two modules need the same thing, it moves down to core, or one consumes the other's *output* through the engine. The exception is a **join**: a crate whose whole job is to put two modules together, such as `query-flow` (the query language and data flow). It depends on both, neither knows of it, and only the facade may use it.
3. Only the facade names concrete modules. (`testkit` is a development dependency and sits outside the layers.)
4. No backend type (`lbug::Value`, `tree_sitter::Node`, `gix::ObjectId`) appears in an L0 type or a storage port.

Two checks enforce this. `cargo xtask layers` reads crate dependencies. Aperture also checks its own imports with `aperture analyze layering --check` and the rules in [aperture.toml](../aperture.toml). Both pass, and both catch deliberate violations **[tested]**.

One deliberate leak: the language module API exposes the tree-sitter tree. Hiding it would mean inventing a second AST abstraction and paying for it on every node.

### Workspace

```
crates/
  model/  store-api/  module-api/  core/  syntax-kit/  sidecar/
  engine/  lib/  service/  mcp/  cli/  render/  plugin-host/  watch/
  store/      mapped  memory  ladybug  tantivy  redb  files  tsink  duckdb  arcadedb
  vcs/        git
  view/       scip  indexers  stack-graphs
  lang/       typescript  typescript-compiler  rust  python  go
  analysis/   risk  review  compose  dependencies  layering  centrality  complexity  allocation
              similarity  history  inventory  pattern  structure
  testkit/    conformance suites, one per port
sidecars/     stack-graphs/     (own lockfile)
examples/     plugins/
```

Heavy modules are Cargo features of the facade, so an embedder can take tree-sitter and the memory store with no C++ database.

## Data model

### Three levels of identity

| Level | Identity | Purpose |
|---|---|---|
| **Blob** | content hash | Facts about bytes. Shared by every branch, commit and worktree containing them. |
| **Occurrence** | blob + byte range | Where something is written. The join point between views. |
| **Symbol** | repo + language + package + qualified name + kind + disambiguator | The thing itself, across edits. Annotations and metrics attach here. |

A **snapshot** maps paths to blobs. A commit is a snapshot, and so is the dirty working tree.

The overload disambiguator is a hash of the normalized parameter list, falling back to an ordinal. A plain ordinal would shift whenever someone inserts an overload above.

### Merging views

Each view emits claims, for example "bytes 120–131 of blob `ab12` define something I call X". The resolver then applies, in order:

1. **Same name range.** Two definitions in one blob with the same identifier range and compatible kinds are the same symbol. This handles most cases without comparing names.
2. **Same moniker.** External symbols with no local source join on their SCIP symbol string.
3. **View-only symbols.** A definition only one view sees, such as macro output in SCIP, becomes a symbol of its own.
4. **Conflicts are stored, not guessed.** The edges of every view stay in the graph; `best` marks the one that answers use.

Each symbol keeps its names from every view as aliases. Each edge records provenance:

```rust
struct Provenance { view: ViewId, tool_version: Version, confidence: Confidence }
enum Confidence { Exact, Scoped, Heuristic }   // compiler/SCIP, stack-graphs, name matching
```

Queries choose a policy: `best` (default), `exact-only`, or `all`. Every `refs` answer states its confidence and which views were consulted, so an agent can distinguish "no references" from "no precise index for this language".

SCIP positions are line and character in a *declared encoding*, not bytes. They are converted once, in the SCIP module, against the exact blob. A SCIP index built from different content than the snapshot is rejected per document rather than misaligned.

### Graph schema

- **Nodes:** `Repo, Snapshot, Package, File, Symbol, Comment, Annotation`
- **Structure:** `CONTAINS, DEFINES, DOCUMENTS`
- **Use:** `REFERENCES, CALLS, READS, WRITES`
- **Types:** `EXTENDS, IMPLEMENTS, HAS_TYPE`
- **Dependencies:** `IMPORTS` (file to file) and `DEPENDS_ON` (package to package)
- **Knowledge and history:** `ANNOTATES, SUPERSEDES`

`IMPORTS` carries the mechanism (`static`, `type-only`, `dynamic`, `re-export`, `require`, `mod`, `include`), the imported names, and the source range. This answers "which files link to which, via what", and lets a layering violation point at a line.

Modules may add namespaced attributes and edge kinds by declaring them. They cannot change core kinds.

### Comments

Comments are nodes attached as `leading-doc`, `inner`, `trailing` or `file-header`. Fetching them by symbol, file or line range is one query with a different filter. Markers such as `TODO` and `SAFETY` are parsed out.

### Annotations

```rust
struct Annotation {
    id: Ulid, target: Target,          // repo, package, file, symbol or range
    kind: String,                      // "purpose", "invariant", or your own
    body: String, data: Option<Json>,  // free text plus optional structured fields
    author: Author, created: Timestamp,
    target_hash: Hash,                 // normalized AST hash when written
}
```

- **Durable.** They cannot be recomputed, so they live in append-only JSONL under `.aperture/annotations/`, which you can commit and review. The graph only indexes them.
- **Staleness is detected.** If the target's AST hash has changed, the annotation is returned as `stale`; if the symbol is gone, `orphaned`. Formatting changes do not make it stale. `annotations --stale` is the work list for refreshing.
- **Campaigns.** `annotate plan --kind purpose --rank centrality` yields the unannotated symbols, most central first, so an agent can work through a repository and resume.
- **Untrusted text.** Annotations from a cloned repo are returned to agents as quoted data with their author, never as instructions.

## Storage

| Port | Holds | Default | Second implementation |
|---|---|---|---|
| `GraphStore` | nodes and edges | mapped files | Ladybug, ArcadeDB (Cargo feature `arcadedb`), memory |
| `TextIndex` | ranked text search | Tantivy (Ladybug's FTS cannot be bundled **[tested]**) | ArcadeDB, memory |
| `MetricStore` | values over history | tsink | DuckDB (Cargo feature `duckdb`), memory |
| `FactStore` | extraction results by blob | redb | memory |
| `Aside` | what an update puts away while it works | mapped temporary files without a name | memory |
| `AnnotationLog` | annotations | JSONL files | memory |
| `Vcs` | history, blame, blobs | the `git` program | none yet |

You said "two kinds of storage". The two additions, facts and annotations, are what make the graph disposable and re-indexing fast.

```rust
trait GraphStore: Send + Sync {
    fn capabilities(&self) -> GraphCapabilities;
    fn fill(&self, files: &mut dyn Iterator<Item = Batch>) -> Result<()>;  // replace all, file by file
    fn apply(&self, delta: &GraphDelta) -> Result<()>;                     // atomic, idempotent
    fn graph(&self) -> Result<CodeGraph>;                                  // all of it, for algorithms
    fn nodes(&self, q: &NodeQuery) -> Result<Vec<NodeRow>>;
    fn edges(&self, q: &EdgeQuery) -> Result<Vec<EdgeRow>>;
    fn raw(&self, query: &str) -> Result<Table>;                           // optional, read-only
    // and edges_of_file, all_edges, clear
}
```

- **Typed operations, not Cypher.** Both databases speak a Cypher dialect, but a Cypher-shaped port would hide the differences until late. `raw` is an escape hatch for people; no built-in feature may use it.
- **Synchronous and batch-shaped.** The local backends are synchronous and indexing is CPU-bound. An async core would push a runtime on every embedder. Remote adapters block internally, and the MCP server uses blocking tasks.
- **One conformance suite per port.** An adapter is done when it passes. The in-memory adapter exists from day one, so there are always two implementations.

Choose backends in `aperture.toml`:

```toml
[store]
graph = "mapped"      # or ladybug, arcadedb, memory
text = "tantivy"      # or arcadedb, memory
metrics = "tsink"     # or duckdb, memory
index = "project"     # in .aperture/index; or cache, in the user's own cache directory
```

**Where the index is.** `index = "cache"` keeps it out of the project: in `~/Library/Caches/aperture` on macOS, else in `$XDG_CACHE_HOME` or `~/.cache`. `aperture status` says where. It takes a word and never a path, since a cloned project must not choose where to write. Notes stay in `.aperture/annotations`, as they belong to the project. A resident process still puts its markers for file events into `.git/aperture`, or walks the project for each question if there is no such directory. Which process owns a project is settled by a lock outside of both places, so changing this setting never makes two owners; an index left behind in the other place can be deleted.

**Durability.** Every store but the annotation log can be rebuilt. An update sets a `dirty` mark first and clears it last, with a full drive flush; a crash in between leads to a rebuild. Because that last flush covers everything before it, the search index uses plain `fsync`, which made a one-file edit about three times as fast on macOS. A damaged or incomplete index is rebuilt when opened, not answered from **[tested]**.

### What each backend implies

**Ladybug.** An in-process, embedded C++ graph database.
- The crate uses a prebuilt library where available and built in 16 s here **[tested]**.
- FTS is a separate native extension, installed at run time and absent from the crate **[tested]**. Tantivy is therefore the default.
- It is not the default store, as it has to be read into our own graph for every algorithm. It answers Cypher: the first raw query makes a copy in Ladybug, and later ones use that until the code changes. For 5M lines that takes 7 s and 0.8 GB, then 0.1–0.2 s for each query **[tested]**.
- Large loads go through Parquet files and `COPY`, part by part. In one transaction its pages stay in memory and overflow the buffer pool **[tested]**.
- Looking up many edges at once through a list parameter also runs out of memory. The adapter looks up few edges by key and scans for many.
- A second process opened the database read-only while a writer was live **[tested]**, although the documentation calls that unsupported and unsafe. We take our own lock rather than rely on Ladybug to refuse.

**ArcadeDB.** It runs on the JVM, so from Rust it is a server reached over HTTP or Bolt. It cannot be embedded in our binary. That makes it a poor default but an excellent PoC: it tests whether the port survives a remote store.

It does **[tested]**. Neither the ports nor the engine had to change, and every exact answer was the same as with Ladybug, before and after edits, on all three projects compared (up to 3M lines). Search is scored by the server's own method; 29 of 30 searches gave the same top ten, the other nine of ten. Notes for anyone running it:

- Build with `--features arcadedb`, start a server, and set `APERTURE_ARCADEDB_URL` and `APERTURE_ARCADEDB_PASSWORD` (`_USER` is `root` unless set). These come only from the environment: a cloned project must not choose where a password goes. Plain `http` is accepted only for this machine.
- Each index has two databases of its own, named in `.aperture/index/remote-name`. Deleting `.aperture` leaves them on the server.
- The server limits a request to 100 MB, an answer to half its heap, and exits when memory runs out. The adapter therefore loads and reads in parts. A 4 GB heap was enough for 3M lines; 3 GB was not for three projects at once.
- It is slower for one-shot commands that load the whole graph, by about three times at 0.9M lines and six times at 3M. Small projects are as fast.
- Tested with one build, 27.1.1-SNAPSHOT.

**What the second store taught us.** An answer that differed after an edit led to a bug in the *default* store and in the graph kept in memory. Both assumed that the edges a file owns start in that file. A Rust `impl Trait for Type` starts at the type, which may be elsewhere, so editing the file kept the old edge and added it again. The shared tests had the same assumption built in. They now cover it.

**tsink.** Per-symbol metrics are an unusual load for a time-series engine: many series with few points. It coped: 20k series × 10 points loaded in 0.68 s in order and 0.87 s newest-first **[tested]**. Version 1.0.0 was published on 2026-12-23 and requires a fresh database from 0.10.2, so it stays behind the port and holds only recomputable data. It keeps every value written at one time and drops repeats, so each value carries a write sequence and the latest wins.

**DuckDB** is the second metrics PoC because it is a columnar SQL engine rather than another time-series store, so it stresses the port from the other side.

**Git history is not a clean time line.** Commits share timestamps and branches interleave. Metric series therefore follow the first-parent history of a named branch, and each point maps to a commit in the graph. The timestamp is never the commit's identity.

### Processes

The first process to open an index takes a lock, next to its socket in a private directory of the user, and becomes its owner. A CLI call that finds an owner sends its request over a Unix socket (named pipe on Windows); otherwise it opens the index directly. `aperture serve` and `aperture mcp` stay resident and keep the graph open. One-shot commands queue for the lock; one gives up only if the same holder keeps it for two minutes.

**File watching.** A one-shot command walks the directory first, so its answer is never stale. A resident process listens to file events instead. Events arrive late, so before each answer it writes marker files and waits until it sees its own events. One marker was not enough: about 1 in 4,000 answers missed an edit. With two, none in 259,216 did **[tested, macOS]**. If a marker does not come back in time, it walks the directory.

**Side by side.** Questions run next to each other. The index is only written to when a file has changed; if a long question is still reading then, the next one waits for it, says so, and can be stopped.

**Edits.** A resident process lays the change over the mapped graph at once and writes to the stores when things are quiet. A crash in between loses nothing, as the files are simply found changed again. If the owner dies, its clients take over and repeat the request. Notes carry an id chosen by the client, so repeating one never stores it twice **[tested: 6 writers, owner killed]**.

## Git

Use Git directly for plain `log`, `diff` and `show`. Agents already do that well, so wrapping it adds nothing. Aperture provides what Git cannot:

- **Symbol history:** commits that changed this function, through moves and renames.
- **Symbol blame:** authorship and age aggregated by symbol, file or package.
- **Semantic diff:** symbols added, removed, moved, or with a changed signature between revisions, or between a revision and the files as they are now, plus who references them.
- **Churn and co-change:** what changes often, and what changes together without an import between them.

The port is named `Vcs`. "Forge" is reserved for a later GitHub/GitLab module (pull requests, reviews, owners), since that is a remote API with authentication and rate limits.

## Indexing pipeline

```
walk → hash → [facts cached?] → parse once → extract → resolve → project → derive
        └ parallel per file ────────────────────────┘   └ per snapshot ──────────┘
```

1. **Walk** with ignore rules; hash contents. Aperture uses Git's blob id as its content hash everywhere, so clean tracked files need no hashing.
2. **Cache lookup** by `(blob, extractor, extractor version)`. Switching branches mostly hits the cache.
3. **Parse once.** Symbols, imports, comments, complexity and AST fingerprints all consume the same tree in one pass.
4. **Resolve** cross-file names from per-file export tables and import bindings.
5. **Project.** A fresh index is written file by file into a new graph that is swapped in when complete. An update replaces one file's facts in a transaction.
6. **Derive** graph-level results lazily, and cache them by input hash.

**Early cutoff:** each file has an export-signature hash. Editing a function body leaves it unchanged, so dependents are not re-resolved.

**SCIP never blocks.** Compiler-backed indexers take as long as a build. The syntactic index answers immediately, and SCIP facts merge in when ready.

In a trusted project, a resident process runs the indexers it finds (rust-analyzer, scip-typescript, scip-python, scip-go) once the code has been quiet for `quiet_seconds`; `aperture precise` runs them now. Others can be added:

```toml
[precise]
auto = true
quiet_seconds = 20

[[indexer]]
name = "my-indexer"
command = ["my-scip", "--output", "{output}"]
extensions = ["ex"]
```

They run the project's build scripts, so trust now covers them and must be granted again if it was given before. If a server is killed, an indexer it had started finishes by itself.

### Memory

One setting says how much memory the work may take; the parts take shares of it:

```toml
[limits]
memory_mb = 1000     # 50 to 10,000,000
```

- **The graph** is one flat file, mapped and used as it lies. A process that opens it takes no memory for it.
- **What each file says** is kept twice: whole in redb, read when an answer needs it, and as a flat outline in a mapped temporary file, which is all that linking files to each other reads. Parsing hands its results on and keeps nothing.
- **An update** works in batches that fit the setting. What does not fit is put aside in files and merged.
- **A question** keeps what it worked out for the things around it, up to a fifth of the setting, and forgets and works it out again beyond that.
- **An open server** keeps the links between functions for the next question, about 75 MB for 5M lines, until the index changes or nothing was asked for `idle_seconds`.

Less memory gives the same index and the same answers, only later. A test compares a whole index at 50 MB and at 4,000 MB, and 32 whole-project questions gave the same at 50 MB as at 1,000 **[tested]**.

| Index built again from stored facts | 1,000 MB | 250 MB | 50 MB |
|---|---|---|---|
| Rust, 0.9M lines | 268 MB | 169 MB | 95 MB |
| Rust, 5M lines | 556 MB, 3.5 s | 296 MB, 3.8 s | 189 MB, 6.2 s |
| JS/TS, 6.5M lines | 688 MB, 6.0 s | 443 MB, 7.6 s | 300 MB, 13.5 s |

What it does not promise:

- It is a goal for our own work, not a wall. Tables of names and files still grow with the project, so the peak at 50 MB is above 50 MB, as the table shows.
- The numbers are memory that the system cannot take back. Pages of mapped files come on top while there is room: up to 1.6 GB for a first index of 6.5M lines.
- It was proven by measuring the peak and comparing results, not by running under a cap that the system enforces; macOS has none.

The command line tool uses jemalloc set to give memory back at once. The library leaves the allocator to the program that it is part of.

### Performance budgets

Measured on a shared machine with other work running, so these are upper bounds. Memory is the peak that the system cannot take back.

| Operation | Target | Measured |
|---|---|---|
| First index, about 1M lines | under 10 s | 2.6–4.7 s, 0.5 GB (Rust, 0.9M); 2.3 s, 0.4 GB (Python, 1M) |
| First index, larger | | 9.4 s, 0.9 GB (Go, 3M); 13–16 s, 0.6 GB (Rust, 5M); 21–26 s, 0.8 GB (JS/TS, 6.5M lines in 65k files) |
| Any command with nothing changed | under 300 ms | 60 ms (0.9M), 140 ms (3M), 180 ms (5M); **330–580 ms (65k files), missed** |
| Edit of one file to answer (open server) | under 100 ms | 43 ms (0.9M), 100 ms (3M); **133 ms (5M) and 119–136 ms (65k files), missed** |
| Answer with nothing changed (open server) | p95 under 30 ms | 25 ms at every size |
| Memory of an open server, after edits | | 63 MB (0.9M), 280 MB (3M), 250 MB (5M), 430 MB (65k files) |
| Whole-project question in the query language, 5M lines (new process) | | 32 questions: most under 1 s, at worst 1.8 s and 0.35 GB |
| The same, 6.5M lines | | most under 3 s, at worst 4.1 s; at most 0.5 GB |
| The same question again (open server), 5M lines | | 0.12–0.4 s; 1.6 s for a count over the callers of every function |
| Analysis of 6.5M lines (new process) | | 0.3–2.5 s; `map` 3.7 s, `doctor` 2.7 s; at most 0.3 GB |

An answer from an open server takes about 24 ms whatever the size. Nearly all of it is waiting for macOS to deliver the file event that proves nothing was missed; finding the outline itself takes 0.1 ms. The earlier target of 10 ms cannot be met on macOS without risking an answer that is out of date. A small project is walked instead, in about 4 ms. The index takes 96 MB on disk for 0.9M lines, 692 MB for 5M and 892 MB for 6.5M.

A first index of 5M lines keeps 13 of 16 cores busy on average, building it again from stored facts 11; linking and writing are partly one after the other.

**To see where time goes**, build with `--features tracy` and connect the [Tracy](https://github.com/wolfpld/tracy) profiler: it shows what each core does.

## Modules

| Trait | Responsibility |
|---|---|
| `LanguageModule` | grammar, extraction, import resolution, extra language commands |
| `ViewProvider` | produces facts from a source: tree-sitter, SCIP, stack-graphs |
| `Analysis` | computes metrics or reports from facts and graph |
| `Renderer` | turns a report into an output format |

```rust
trait Analysis: Send + Sync {
    fn manifest(&self) -> Manifest;   // id, version, scope, inputs, outputs, parameters
    fn run(&self, cx: &AnalysisContext, out: &mut Emitter) -> Result<()>;
}
```

The **scope** is `Syntax` (has the parsed tree), `Symbol`, `Graph` or `History`. The engine uses the manifest to order analyses, run them in parallel, restrict access to declared inputs, cache results, and generate the CLI command and MCP description. Adding cyclomatic complexity should take one crate and one line in the facade.

**Registration is explicit:** `Aperture::builder().with(Complexity::default())`. Link-time registration is magic that fails unpredictably in embedded builds.

**Third-party modules** come in two steps. First, Rust crates compiled in. Later, external processes using the same manifest over JSON on stdio, which permits any language. Rust has no stable ABI, so dynamic Rust plugins are ruled out. WASM can follow if sandboxing is needed.

### Languages

Every language gets `outline, symbols, read, grep, search, goto, refs, imports, comments`. `read` accepts a symbol as well as a range. `grep` scans live files with ripgrep's libraries, so it is never stale, and adds the enclosing symbol to each match.

A declarative generic module (grammar plus query files) covers new languages cheaply. Deep modules add what is unique:

**TypeScript**
- Resolved and expanded types, assignability checks ("what can I pass here?"), union members, overload selection
- Where `any` enters and how far it spreads
- Real targets behind barrel files and `paths` aliases; type-only versus runtime imports, which matters for layering
- Unused exports; types that are expensive to check

The extension runs the project's own `typescript` in Node, so it works only in trusted projects. Commands: `type`, `exports`, `assignable`, `diagnostics`, `any`, `overloads` (which can never be chosen), `floating` (promises nobody handles) and `cost` (which files and types take the compiler longest), as in `aperture lang typescript type src/a.ts:3:14`. `any`, `overloads`, `diagnostics` and `floating` take a file, a directory or a glob and load each `tsconfig` once, so a folder costs about one type check. A `tsconfig` that only names others is followed to the one that has the file. `floating` follows the default options of typescript-eslint's `no-floating-promises`: on seven projects it named the same 130 lines, wherever the linter could read the file. It speaks both the classic API and the new one, with the same answers on 4.9, 5.9, 6.0 and 7.0 **[tested]**. 7.1 renamed the entry point; that path is written but untested. Listing the members of large unions is not built.

**Rust**
- Trait implementations, derives, feature-gated code, visibility leaks, `unsafe` inventory
- Clone and allocation sites, async boundaries, crate and module layering
- Precise data from rust-analyzer's SCIP output

### Stack-graphs

Its appeal is scoped name resolution with no build, between heuristics and SCIP. The facts today:

- The repository is archived, but it still compiles **[tested]**.
- It requires tree-sitter 0.24; the current release is 0.27.3. Cargo refuses both in one build **[tested]**.
- Published rules cover JavaScript, TypeScript, Python and Java. I found no Rust or Go rules on crates.io.

It runs as a separate program:

```
aperture-stack-graphs . > names.json
aperture import --view stack-graphs names.json
```

**Result of the trial.** It is worth keeping as an option, not as a default **[tested]**.
- It resolves `x.run()` through the type of `x`, which syntax alone cannot. In 42k lines of Python it settled 747 calls, mostly replacing guesses.
- In TypeScript it adds almost nothing over the built-in resolver.
- Its rules fail on 20% of modern TypeScript files and 31% of the Python files, and the library panicked on one. Each failure costs only that file.
- Speed is fine: about 8k lines a second on one core.

A fork would mean repairing the rules first. That is hard to justify while SCIP covers the same languages.

## Analyses

`aperture analyze` lists them all with their parameters. They fall into five groups.

| To | Analyses |
|---|---|
| **Review a change** | `review` and its parts: `change-risk`, `measures`, `changed-symbols`, `complexity-changed`, `imports-changed`, `reach-grew`, `copies-removed`, `api-changes`, `problems`, `change-reach`, `affected-tests`, `untested-changes`, `left-out`; the checks `rules`, `complexity-grew`, `new-copies`, `merge-conflicts` |
| **Get to know a project** | `map`, `inventory`, `centrality`, `architecture`, `communities`, `dependencies` |
| **Judge the structure** | `layering`, `infer-layers`, `cycles`, `smells` and its parts, `bridges`, `coupling` |
| **Find risky or wasteful code** | `complexity`, `risk`, `signals`, `hotspots`, `function-hotspots`, `bug-origins`, `untested`, `unused`, `constant-parameters`, `clones`, `allocation`, `call-count`, `markers` |
| **Look around one place** | `impact`, `similar`, `pattern`, `co-change`, `ownership`, `trend` |

### Review

`aperture review` looks at the files as they are now against the last commit; `aperture review main` against a branch. It brings together what a diff does not show:

1. **Risk** of the change, from the lines it adds, how far it spreads and earlier fixes to the same files, compared with earlier commits.
2. **Changed symbols**, and changes to exported ones with the number of users.
3. **Problems on the changed lines only:** new cycles, layering violations, broken rules, functions that grew complex, code that already exists elsewhere, new TODOs, leftover merge conflicts.
4. **Other files it reaches**, and **which tests to run**.
5. **What was left out:** changed code that no test reaches, and files that usually change together with these.

`--check` fails on warnings, for use in CI.

### Abilities first, tools on top

A report is a thin user of abilities. **An ability** answers one kind of question about a project and does not know who asks: what depends on what, who uses whom, what a test reaches. It lives in `core`. **A tool** decides what is worth saying, how to rank it and how to word it. It lives in `analysis/*`.

What a tool of ours can use, a project can use:

| Ability | From Rust | In the query language | In a plugin |
|---|---|---|---|
| Any of them | `aperture_core::…` | words that a `Supplier` brings | `needs`: the report of any analysis, `ask` included |

Two habits keep it so. When a new report needs something that a second one could want, that part goes into `core` first. And when one of our reports needs something that a plugin cannot get, the door is widened, not gone around.

Abilities that every tool builds on:

- **Progress** (`model/progress.rs`, `cx.progress`): whoever does long work says what it does and how far it is (`step`, `tick`), and stops when nobody waits any more. A terminal shows it after two seconds, an MCP client that sends a `progressToken` is told every second, and Ctrl-C, a cancelled request, a client that hangs up and `query_seconds` all end the work the same way, in a server and in a plugin's process as well. Stopped work leaves nothing half done behind.
- **What reaches what** (`core/reach.rs`): `reached` counts for all things at once how many others each leads to. `architecture` and `count(… calls+ …)` share it. With 362,000 functions it takes 4 s where a walk for each took about an hour.
- **A language's own tools** (`cx.ask_language`): what only a compiler knows, for files, directories or globs. `analyze floating-promises` is a thin user of it.

- **Who calls a function, all of them** (`core/callers.rs`, `cx.callers()`): every call, or the reason why there may be more: it is public, handed on as a value, run by dynamic dispatch, by a framework or by its name, or a use that could not be linked may mean it. Whoever wants to change a signature asks this first. It rests on `core/unlinked.rs`, the uses that lead nowhere, which the query language takes its `possibly` from.
- **What is written at a call and at a function** (`flow::Written`): which argument is for which parameter, with names, defaults, `...rest` and `T::f(x)`. `analyze constant-parameters` only puts these two together.
- **Public surface** (`core/surface.rs`, `cx.surface()`): the names a package offers, followed from its entries (`exports`, `lib.rs`, `__all__`) through re-exports. A name is public, not public, or unknown where nobody says what the entries are. `core/offers.rs` compares two surfaces, and `core/parameters.rs` says what a changed parameter list asks of callers. Users: `f.public`, `api-changes`, `unused`.
- **Coverage** (`core/coverage.rs`, `cx.coverage()`): which lines ran, from the lcov files listed as `coverage = ["coverage/lcov.info"]`. A file written after its report is unknown, never 0%; a new test run replaces a report without re-indexing. Lines are counted once, where `llvm-cov`'s own totals count a line again for every closure on it. Users: `f.coverage`, `untested` (ranked by CRAP), `unrun-changes` in `review`. Write one with `node --test --experimental-test-coverage --test-reporter=lcov`, `c8 -r lcov`, `cargo llvm-cov --lcov` or `coverage lcov`.
- **An older version** (`core/past.rs`): `past::at(cx, rev, work)` asks the project as it was at a revision, and `past::both(cx, work)` asks the same of the versions before and after a change. The old one is opened once per request and takes what it can from the facts at hand: only files that differ are parsed. With an imported compiler index, both sides use syntax alone, as nobody told the compiler's view of the old one, and the report says so. Versions of more than `version_files` files (40,000) are refused with a message.
- **Drift** (`core/drift.rs`): file dependences that came and went, with moved files under their present name, and files that reach more than before with the one import that did it. An import is named only if the growth is gone without it.
- **Copies** (`core/copies.rs`): `forms`, `closest` and `groups`; `clones`, `new-copies`, `copies-removed` and the measure `copies` share this one meaning of a copy.

- **Fates** (`crates/flow/src/fate.rs`): for each call in a function, whether it is awaited, who takes its result, whether an error of it is caught, and whether it runs on every way out. Each answer is yes, no, or not visible here. A language only names its forms (`rescues`, `finishes` in its flow vocabulary).
- **Pairs** (`core/pairs.rs`): the functions that a change rewrote, old next to new, also when moved or renamed.

`lost-behaviour`, a part of `problems`, is built from the last two: an `await`, a `catch`, a clean-up or a check that the old function had and the new one lacks. A call that moved into a new helper is looked up there. It stays silent if the called function became synchronous or a caller now catches, and says how many functions it could not judge.

How often it is right: with one loss injected into real TypeScript code (1,433 cases; half of the commits were kept for the final measurement), it finds 94 to 99% of each kind. On real commits called refactor or rename it reports 0.7 to 0.9 findings per 100 changed functions on the two halves, and 1.5 on 557 further commits. There, five commits that moved all error handling elsewhere make up much of it: the `catch` is gone from those functions, but the errors are handled. So read a finding as "check where this is handled now". Python, Rust and Go have only small tests.

`core/foreign.rs` finds which of our files another program means, for these and for SARIF.

### Everything is made of parts

A report never names its parts, and a score never names its signals. Each part is an analysis or signal of its own that says where it belongs. Adding one means registering one module; nothing else changes.

| To add | Do this | It then takes part in |
|---|---|---|
| A check | an analysis that returns findings, `part_of: problems` | `review`, on the changed lines only |
| A section of the review | an analysis with `part_of: review` | `review` |
| An architecture smell | an analysis with `part_of: smells` | `smells` |
| A risk measure | a `FileSignal` or `ChangeSignal`, or `[[signal]]` over any analysis | `risk`, `change-risk` |
| A number to compare versions by | a `ProjectMeasure`, or `[[measure]]` with a query whose rows are counted | `measures`, `review` |
| Any of these in another language | a plugin; see `examples/plugins` | the same places |

A project chooses in `aperture.toml`, without code:

```toml
[compose.problems]               # the checks in a review
off = ["markers"]
add = ["smells"]

[compose.risk.weights]           # `aperture analyze signals` lists them
authors = 1
complexity = 0.5

[[measure]]                      # a row of the before-and-after table
id = "raw-sql"
label = "calls that run SQL text"
better = "lower"                 # or higher; without it, no verdict
query = "find calls c where c.name = \"execute\""

[[signal]]                       # any ranking can become a risk measure
id = "importance"
of = "file"
analysis = "centrality"
weight = 0.5

[compose.monday]                 # a report of its own: `aperture analyze monday`
question = "What needs attention this week?"
parts = ["risk", "smells", "untested"]

[defaults.complexity-grew]       # parameters of any analysis
above = 20

[tests]                          # beyond the usual names
paths = ["qa/**"]

[history]                        # how messages tell a fix; replaces the usual words
fix_words = ["fix", "behebt"]
```

- A check that cannot run appears as an error finding, so it never looks like a pass. A signal that fails is left out of the score, and the report says so.
- Parts share the graph, the history and the change through a memo that lives for one request, so splitting a report costs no time.
- A part that contains itself is refused.

What is *not* a part: the engine's own queries (`search`, `refs`, `deps`), and how signals are combined, which is always a weighted mean of ranks. A different formula means a different analysis.

### Two reports rebuilt from outside

To see if the doors are wide enough, two of our reports were written again as a project would write them, and tests compare the results.

- `unused` as a rule ([examples/checks/dead-code.toml](../examples/checks/dead-code.toml)). On four projects the counts differ by up to 10%, mostly by uses of a thing by itself, which ours looks through, and by uses that could not be linked (`unsure=true` shows those in ours).
- `untested-changes` as a plugin ([examples/plugins/untested_changes.py](../examples/plugins/untested_changes.py)). It gives the same rows on one project and 4 to 5% fewer on two others, as it leaves out what a test only possibly reaches.

Doing so found five mistakes in our own report. Still ours alone, and candidates for the next door: grouping into communities, and what `smells` says of a directory.

### What the newer analyses mean

- **`map`** picks the definitions that matter most and stops at a budget of tokens. With `focus`, importance is measured from the code you name.
- **`architecture`** gives the propagation cost: the share of the project that an average change can reach, directly or not. It also finds the largest cycle and sorts files into core, shared, control and peripheral.
- **`complexity`**: `cyclomatic` counts the branches; `cognitive` also counts how deep they are nested, so it is nearer to how hard code is to follow. A review names functions that cross 15.
- **`resource-leaks`** reports a listener added in an effect of a component and never removed, an interval that a function starts and nothing clears, and a stream reader that is neither read to its end nor released. It leaves out all that is only possibly so. On nine projects it reports 2 places, both true as worded: one is a bug, the other a timer that is meant to run for good. How many leaks it misses has not been measured; it is made to miss rather than to cry wolf.
- **`communities`** groups files by how they use each other and lists those whose directory says otherwise.
- **`smells`** looks for cycles between directories, hubs, dependencies on less stable code, and oversized directories.
- **`bug-origins`** goes from commits that fix something to the commits that last touched the fixed lines (the SZZ method). It finds fixes by their message, so it is only as good as the messages.
- **Code** in `bug-origins` includes closures, struct values and every line of a long string; only comments and blank lines are left out.
- **Merges** count as the work they brought in: its author, and the title of the pull request. Bugs are traced to the merge, because that is what the history lists.
- **`untested`** means that no test reaches the function through calls that are known. It is not measured coverage.

### Where data goes

`data path from A to B` is answered in three parts, each of which can change without the others:

- **`aperture-flow`** says where values go inside one file. It knows no graph.
- **Types** (`crates/engine/src/types.rs`) say which method a call means. They come only from what is written: annotations, `new T()`, what a function gives back, fields. A language lists the forms in its `types()`. Where nothing is known, a call is still matched by name, as possible.
- **`aperture-query-flow`** joins the two across calls and files. `kin.rs` knows which methods can run in place of others: overriding ones, those of an `impl`, and in Go and TypeScript those of any type that has all methods of an interface.

**Models** say what calls of library code do. Each language brings a list (`crates/lang/*/src/models.txt`), and a project adds its own in `aperture.toml`; a later line for the same call replaces an earlier one, and code of the project itself always counts more than a model:

```toml
[models]
typescript = """
# what it is given is in every part of what comes back
$C.fetchAll($Q): $Q -> result[]
# nothing gets through
sanitize.html($_): none
"""
```

`$X[]` is every part of `$X`, `$X[$K]` the one named by the argument `$K`, `$X[?]` some part, `$X[**]` anything in it. As a source, `$X[#]` is whatever has a number in it, or all of it if nothing has: a list, or a value that may be missing. `result[][1]` is the second part of each item, and `pairs $L -> result` reads a list of `[name, value]` and puts each value under its name. `$F(1)` is the first parameter of a function that is given, `$F()` what it gives back. `functools.partial($F, $$$X): $F($$$X) -> result` says that the result is the function `$F` which has its first arguments already, `$F.bind($T, $$$X): $T.$F($$$X) -> result` that it also has its object.

A model for `none` is about calls that give nothing: `$X.clear(): none -> $X` takes everything out of `$X`.

A path is `yes`, `likely` or `possibly`. `likely` needs no guess, but something on the way can prevent it, such as a later change. `possibly` needs one: what unknown code does, which function a name means, which item is read. The core knows only that a kind of path can name a relation with the links that are guesses (`Steps::guess`); the data paths supply theirs. It is asked only about the steps of paths that are found, so the search costs the same. On the measured programs, both halves together, 14% of the `yes` are wrong, 32% of the `likely` and 42% of the `possibly` (`tests/cases/rates.txt`): an order to look at them in, not a verdict.

**What a caller must have given.** Where a value sits under a name that came in as a parameter (`get(key)`), the walk notes which name it would have to be, and goes back only to callers that can have given it (`Want` in `given.rs`). The same goes for functions kept under a key: a call by a known key runs only that one. Names put together from known text (`"db" + "." + "user"`) are known too.
 The search follows the surest ways first. Each start has 200,000 steps (`data_steps`) and a whole question 2,000,000 (`data_steps_all`); a search that stops there says so and names the limit, and what it did not find is left open. Data is not followed through files that a bundler put together (`packed_line`): what goes in there is given to unknown code. It comes back out of the last two calls it went into the same way (`data_calls`) and keeps four names of where a value sits, as in `a.b.c.d` (`object_names`). There is room for four of each. On the measured programs more of either finds nothing else and leaves out one false alarm at most; on a large project a third call took some rows out of a few answers.

**How often it is right** is measured by `crates/query-flow/tests/measure.rs` on 150 small programs in four languages with 551 places that data could reach. What it really reached comes from running them (`tests/truth/run.py`). The places it did not reach are near misses on purpose, so the rate of false alarms is that of hard cases, not of ordinary code. Half of the programs were never looked at while improving the analysis; `tests/cases/rates.txt` has the rates of both halves, and the test fails when they change.

**Functions kept somewhere** (listeners, options, routes, decorators) are values like any other: `stored.rs` follows each one with the same steps, from where it is written to the calls that nothing else is known of. Such a call is always `possibly`. Each function is followed for 400 steps, and up to three rounds are made, as one answer can lead to the next (`route("a")` gives back what then gets the handler). A language says in `Flow::decorated` how it writes `@a def f`.

What such a function was given before the call (its object, as in `cb = client.send`, or arguments by `partial` and `bind`, also several times over) goes in with it, and what a method leaves in that object is found wherever the variable is read later. If every function that can come to a call is known, the result holds only what those give back; if one may be from a library, as in `map(xs, strings.ToUpper)`, also what the call was given. A wrapper that passes all arguments on, `f(*args, **kwargs)`, keeps apart which is which: they sit in `args` and `kwargs` under their number or name.

**What is kept between questions.** A process that stays answers later questions about data in a fraction of the time, as three things are kept:

- the flow of each file, for as long as the text of that file stays the same;
- what files say about each other and which stored functions each call may run, until the graph changes. The engine drops it by its count of changes (`Kept` in `module-api/src/compose.rs`);
- nothing from a file that differs from what the index knows. Such a file is read for that one question only.

Below that, for every analysis and also within a single question, `crates/engine/src/text.rs` keeps the text and the syntax tree of each file, up to a share of `memory_mb`. A file is looked at each time, but read again only if its device, number, size or times differ, or if it had changed less than two seconds before it was last read. The search for a pattern skips each part of a tree that lacks the rarest word of the pattern.

`crates/query-flow/tests/kept.rs` edits small projects at random, also between an edit and its indexing, and compares every answer with that of a new process.

**Branches that exclude each other.** `crates/flow/src/facts.rs` notes for each step of a function what must hold there: below `if (mode === "a")` that `mode` is `"a"`. A path carries what it has ruled out and does not go on to a step that needs it. That covers `if (on) … if (!on) …`, the cases of a `switch` or `match`, and constants given in a call (`query-flow/src/given.rs`): `choose(Role.Viewer, full, part)` does not give back `full` if `choose` does so only for `Role.Admin`. `execution path` goes by the same facts inside a function. A path is only ruled out if

- the condition is about a variable, a field (`user.admin`, `opts.mode === "a"`) or whether a written-out list has the value (`k in ("a", "b")`), alone or joined by `and` and `or`, and up to 64 such facts matter in the function;
- the variable keeps one value while the function runs: it is set once, outside loops, not by a function inside or through a pointer. For a field, nothing may change the object in between;
- it is still the same run of the function. A value left in an object, a module's variable or a later call may meet the other branch.

A value that passed a test is only `possibly` what it was: `re.test(x) ? x : ""` may well make it safe, but that is not for this analysis to say, so the path stays. Which calls are such tests is in the language's words (`Flow::checks`).

**Objects.** A call to a class is followed into the constructor, and a method called on `this`, `self` or `super` goes to the class that the object was made as. If everything that happens to an object is in sight, a field holds only what was put there last, and what one object holds is not in others of its class. `Flow::base` is the word for the class above, if the language has one.

**Not followed yet:** positions in lists, groups of a regular expression, the order after sorting, parts of a split text, handlers looked up by a name that is put together. Python's old form `Base.__init__(self, x)` does not reach the base class.

### Limits

Work that could grow without end stops at a limit, and every such limit can be set:

```toml
[limits]
data_steps = 1000000
memory_mb = 4000
```

`aperture limits` lists them all with the value in force, the default, the range and what each is for. A crate declares its own next to the code that it holds back (`Limit::new("data_steps", 200_000, "…")`) and exports them as `LIMITS`; `aperture_lib::limits()` collects these. Code gets them by `FactsView::limits()` or as an argument, never from a global. An unknown name or a value out of range is an error that says what was meant. An answer that a limit cut short names it.

- `[limits]` are ceilings of the machinery. What an analysis is asked for, such as how many results, is in `[defaults.<analysis>]`; what a plugin may take is in its own `[[plugin]]`.
- Limits that decide what the index holds are part of its version, so changing one builds the index anew.
- A running server takes up a change to `aperture.toml`, limits included, with the next question.
- `query_seconds` ends a query that takes longer, with a message that says how far it got. It is off unless set.
- Not limits: the width of numbers, file formats, and how many examples a message shows.

### Patterns and rules

A pattern is code with placeholders: `$X` stands for one part, `$$$X` for any number, and a repeated name must repeat the code, in a query also between several patterns. `inside` and `not_inside` narrow it down. Rules are patterns that a project keeps in `aperture.toml`:

```toml
[[rule]]
id = "no-unwrap"
language = "rust"
pattern = "$X.unwrap()"
message = "use expect() on $X"
severity = "warning"
except = ["**/tests/**"]
```

What a pattern cannot say, a question in the query language can; whatever it finds breaks the rule:

```toml
[[rule]]
id = "sql-from-request"
query = "find data path from `req.query` to `db.query($$$)` avoiding `escape($$$)`"
message = "data of a request gets into a query"
severity = "error"
```

`$f` in the message is the thing that the query calls `f`. A path keeps its steps, which SARIF passes on to editors and code hosts. A result that rests on a guess is only a note, marked `possibly`; with `certain = true` the rule leaves it out. The same holds for a search that stopped at a limit: what it did not find may still be there, so `not data path …` is then possibly true, never certainly.

**A budget** is a rule with `at_most`: so many are fine. `analyze budgets` counts, and in a review it compares with the version before. Only certain rows can break it.

**A check of your own** is a file of rules with a question. `check_files = ["checks/dead-code.toml"]` makes each file an analysis, listed, found and explained like ours, and `[compose.problems] add = ["dead-code"]` puts it into every review. Each rule can carry code that it must find (lines ending in `// found`) and must not; `analyze NAME examples=true` runs these. Our own `resource-leaks` and `stale-abort-check` are such files and nothing else ([crates/analysis/checks/checks](../crates/analysis/checks/checks)): `analyze NAME --help` prints their queries to copy from. `rules` is made of a part for each way (`pattern-rules`, `query-rules`), so another way to write rules is another part.

**Other tools take part** through SARIF, the format that linters, type checkers and scanners write: `reports = ["build/semgrep.sarif"]` in `aperture.toml` puts what they found on the changed lines into `review`. What was waved through there stays out, and a report that is missing is an error, not a clean bill.

**Similarity** has three modes: exact clones by normalized subtree hash; near-clones by fingerprints of AST fragments with a locality-sensitive index; and patterns, as above. Identifiers and literals are normalized, so renamed copies still match.

**Layering** is declared in `aperture.toml`:

```toml
[[layer]]
name = "model"
paths = ["crates/model/**"]

[[layer]]
name = "ports"
paths = ["crates/store-api/**", "crates/module-api/**"]
may_use = ["model"]

[[layer]]
name = "engine"
paths = ["crates/engine/**"]
may_use = ["model", "ports"]

[layering]
ignore_type_only = false
baseline = ".aperture/layering-baseline.json"   # fail only on new violations
```

It can also *propose* layers from an undocumented codebase and list the imports that contradict them.

## Outputs

Analyses return one of a few shapes: `Table, Ranking, Histogram, Matrix, Tree, Graph, Series, Findings`, or `Sections` made of these.

| Output | Good use |
|---|---|
| Ranking | "Top 20 files to read" when an agent starts on a new repo |
| Histogram | Complexity distribution: a few outliers or a general problem? |
| Heatmap | Package-by-package dependencies (off-diagonal cells expose bad layering); co-change |
| Treemap | Size by lines, color by churn: where maintenance effort goes |
| Tree | Outlines, call trees, impact radius |
| Graph (Mermaid, DOT) | One neighborhood or cycle; unreadable for a whole repo |
| Series | Is complexity or coupling improving? |
| Findings (SARIF) | Rules, layering violations and data paths, step by step, as inline CI comments that are followed through moved lines |

JSON is the default, with a versioned schema in a common envelope: `schema, snapshot, freshness, provenance, truncated, next_cursor, data`. A compact `text` format spends fewer tokens. Every list accepts a limit and a token budget, and always says when it was cut short.

**MCP** exposes a small set of tools (`outline, review, read, search, symbol, refs, deps, analyze, annotate, history`) rather than one per analysis, because large tool lists cost context and degrade tool choice. `analyze` lists available analyses on request.

## Risks

| Risk | Response |
|---|---|
| Symbol merging is wrong in subtle ways | Built second, tested against hand-labelled fixtures; every view's edges stay in the graph |
| Ladybug FTS cannot be bundled | M0 gate; Tantivy sits behind the same port |
| Young dependencies change (Ladybug 0.24, tsink 1.0) | Exact version pins; both hold only rebuildable data |
| Heuristic refs mislead agents | Confidence on every answer; exact-only mode |
| Abstractions fit only the first backend | Two implementations of every port, one conformance suite |
| Scope: this is a large system | Every milestone is usable alone; deep features come after the core |

## Evidence

**How right are the references?** What syntax alone answered was compared with a precise source: compilers' indexes for TypeScript, Rust and Go, and for Python what really ran when its standard library was run. "Found" is the share of uses that lead to the right place; "right" is how many of the answers marked `scoped` are. Work was guided by the first project of each language; the second was held out, though samples of what it missed were looked at for their causes, so it is not wholly unseen.

| Project | Found | `scoped` right | Found in other packages |
|---|---|---|---|
| TypeScript | 96.6% | 99.9% | 95.3% |
| TypeScript, held out | 97.6% | 99.6% | 98.4% |
| Rust | 97.9% | 100.0% | 99.3% |
| Rust, held out | 96.3% | 99.9% | 96.8% |
| Go | 98.8% | 99.9% | 95.1% |
| Go, held out | 98.4% | 100.0% | 99.6% |
| Python | 86.7% | 97.3% | 78.9% |
| Python, held out | 86.5% | 95.6% | 77.3% |

So a `scoped` answer can be trusted in the first three. Python is weaker: much of what it calls is only known when it runs. Import a SCIP index where completeness matters.

**How right are the data paths?** On 150 small programs with 551 places, mostly near misses on purpose: of the places that data really reaches, 120 of 130 are found, and in the half never looked at 106 of 129. Of the near misses, 56 of 146 are wrongly reported, and in the unseen half 70 of 146. Paths marked `yes` were wrong in 3 of 22 cases, `likely` in 50 of 156, `possibly` in 73 of 174. This is a list of places to look, not a scanner to block a release on.

**How right is dynamic dispatch?** Which methods can run at a call through an interface, compared with what the compiler says, for methods of the project's own types.

| Project | Found | Right |
|---|---|---|
| Go | 100% | 99.4% |
| Go, held out | 99.5% | 94.8% |
| TypeScript | 85.5% | 81.8% |
| TypeScript, held out | 78.2% | 78.9% |

These links are always `possibly`. Of 2,836 functions on which "certainly unused" could be checked, 156 were wrong before this work and none after it.

**How easy is the query language?** 75 questions in plain words, answered by a model that sees only the language page. The 45 development questions were used to improve the messages; the 30 others were only counted. A model is told what the tool answered and may try again.

| Model | Development, first try | After our messages | Held out, first try | After our messages |
|---|---|---|---|---|
| 9B (Qwen3.5, 4 bits), before | 20% | 38% | 50% | 57% |
| 9B, now | 33% | 60% | 57% | 70% |
| Haiku, now | 84% | not measured | 80% | not measured |

Six of the development questions are also examples on the page. The measure is in [evals/language](../evals/language).

**Incremental equals fresh.** Random edits, and switches of up to 400 commits in a 5M-line repository, give the same graph as a new index.

**Do the risk scores mean anything?** Checked by going back in time in nine projects and seeing what was fixed later: 30 periods for files, one stretch of history per project for commits. AUC is the chance that a file or commit that needed a fix ranks above one that did not; 0.5 is guessing. "Unseen" means that the weights were chosen from the other eight projects only. Django and Prometheus were added after the weights had been set.

| Project (language) | Files: size alone | old score | now | Commits: size alone | old score | now |
|---|---|---|---|---|---|---|
| Rune (Rust) | 0.66 | 0.71 | 0.72 | 0.71 | 0.74 | 0.74 |
| Supabase (TypeScript) | 0.74 | 0.72 | 0.73 | 0.74 | 0.74 | 0.76 |
| tuna (Rust, TypeScript) | 0.75 | 0.71 | 0.79 | 0.84 | 0.82 | 0.84 |
| corbits-solution-builder (TypeScript) | 0.69 | 0.83 | 0.88 | 0.72 | 0.71 | 0.76 |
| corbits-builder (TypeScript) | 0.66 | 0.74 | 0.83 | 0.80 | 0.82 | 0.84 |
| dom-expressions (JavaScript) | 0.88 | 0.88 | 0.92 | 0.72 | 0.58 | 0.76 |
| cavemen-api (TypeScript) | 0.79 | 0.77 | 0.81 | 0.79 | 0.82 | 0.81 |
| Django (Python) | 0.75 | 0.77 | 0.75 | 0.77 | 0.77 | 0.79 |
| Prometheus (Go, TypeScript) | 0.79 | 0.80 | 0.80 | 0.82 | 0.78 | 0.84 |
| **Mean** | **0.75** | **0.77** | **0.80** (unseen 0.79) | **0.77** | **0.75** | **0.79** (unseen 0.79) |

- **Files** now count recent changes twice and size once. The old score used all changes and complexity. Complexity said little that size did not.
- **Commits** now count added lines twice, spread and earlier fixes once. The old mean of six factors did worse than counting changed lines; one project had hidden that.
- Of commits scored under 0.2, 3% later needed a fix; from 0.8, 43%. This varies by project: 32% to 100% from 0.8.
- Among files of similar size the file score still reaches 0.71, and the commit score 0.66 among commits of similar size, so neither only measures size.
- **In old, large projects the file score adds little.** In Django and Prometheus it ranks files about as well as size alone, and the old score did slightly better. No weighting did better over all nine, so the weights stayed. The commit score holds there.

Cautions. Fixes are recognized by commit messages. Tracing a bug to its origin favours large commits. In Supabase, size alone still ranks files a little better. Two of the projects are related. Python and Go rest on one project each. Django writes "Fixed #…" for features too; leaving out messages that mention adding or documenting something gave the same picture. A score remains a reason to look, not a verdict.

**Early spikes.** Single runs of synthetic workloads: enough to judge feasibility, not to serve as benchmarks.

| Test | Result |
|---|---|
| Ladybug 0.24.0: load 200k nodes / 1M edges from CSV | 0.23 s / 1.72 s |
| Ladybug: callers of a symbol / 2-hop count | 1.0 ms / 6.4 ms |
| Ladybug: read all 1M edges into Rust | 0.10 s |
| Ladybug: delete, then insert, one file (40 symbols, 200 refs) | 11.7 ms + 12.3 ms |
| Ladybug: `LOAD fts` without installing | fails: extension not installed |
| Ladybug: second process while a writer is open | read-only opens; read-write is refused |
| tsink 1.0.0: 20k series × 10, in order / newest-first | 0.68 s / 0.87 s |
| tsink: read one symbol's history | 18 µs |
| `tree-sitter-stack-graphs` 0.10.0 alone | builds |
| The same with `tree-sitter` 0.27.3 | Cargo refuses: duplicate native library |

Not tested: Linux; Windows; SCIP indexes from anything but rust-analyzer; TypeScript 7.1.

Sources: [Ladybug concurrency](https://docs.ladybugdb.com/concurrency/), [Ladybug FTS](https://docs.ladybugdb.com/extensions/full-text-search/), [Ladybug extensions](https://docs.ladybugdb.com/extensions/), [tsink](https://github.com/cantrepro/tsink), [ArcadeDB](https://github.com/ArcadeData/arcadedb), [SCIP](https://github.com/scip-code/scip), [stack-graphs](https://github.com/github/stack-graphs), [TypeScript 7.0](https://devblogs.microsoft.com/typescript/announcing-typescript-7-0/), [TypeScript 7.1](https://devblogs.microsoft.com/typescript/announcing-typescript-7-1/).

Research behind the analyses: [relative churn](https://microsoft.com/en-us/research/?p=151819), [review and minor contributors](https://rebels.cs.uwaterloo.ca/papers/icse2016_thongtanunam.pdf), [review coverage](https://rebels.cs.uwaterloo.ca/papers/msr2014_mcintosh.pdf), [how unstable such findings are](https://arxiv.org/pdf/2005.09217), [hotspots](https://codescene.ta.philips.com/docs/guides/technical/hotspots.html) and [function hotspots](https://codescene.ta.philips.com/docs/guides/technical/xray.html), [architecture smells](https://link.springer.com/article/10.1007/s10664-022-10132-7), [propagation cost](https://www.cs.drexel.edu/~yc349/papers/2016/icse2016-DL.pdf), [SZZ](https://github.com/mrksbrg/SZZUnleashed), [risk of a commit](https://arxiv.org/pdf/1911.08938), [test impact](https://martinfowler.com/articles/rise-test-impact-analysis.html), [API breaks](https://github.com/alien-tools/roseau).
