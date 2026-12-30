# Aperture architecture

Aperture is a Rust library that indexes code and answers questions about it. The command line tool and the MCP server are thin clients of that library. To embed it, start with [crates/lib](../crates/lib/src/lib.rs). `aperture ask` without a query explains the query language that rules and measures use below.

Statements marked **[tested]** were measured from 2026-12-23 to 25 on an Apple M3 Max. [Status](build-plan.md#status) lists what is and isn't built.

## Decisions

| Decision | Reason |
|---|---|
| Every indexer emits **facts** about a range of bytes in a file's content. A resolver merges them into symbols. | What a syntax tree, a compiler's index (SCIP) and stack-graphs (name resolution without a build) say about the same code then ends up in one symbol. |
| The graph is **rebuildable**, never the source of truth. | Backends can be swapped, and a format change costs a rebuild, not data. |
| Storage is several small ports. | Graph, text, metrics, facts and annotations are used differently and have different backends. |
| Graph algorithms run on our own graph, a flat file mapped into memory. | Results are the same on every backend, and opening it doesn't load it into memory. |
| One process owns an index; others talk to it over a local socket. | Two processes must not write the same index. |
| Analyses return typed **reports**, which renderers turn into JSON, text, SVG and so on. | Any analysis works with any suitable output. |
| Stack-graphs runs as a separate program. | It can't be linked with the current tree-sitter **[tested]**. |

## Layers

```
L9  cli          aperture-code
L8  mcp          aperture-mcp
L7  service      one request format; one owner per index, shared over a socket
L6  facade       aperture-lib          composition only: picks modules, wires them
L5  features     feature/*             annotations · versions: built on the engine, which knows neither
L4  joins        query-flow            query-flow joins query with data flow; only the facade uses it
    engine       ingest · resolve · query · analysis scheduler
L3  modules      store/*   vcs/*   view/*   lang/*   analysis/*   query   render   plugin-host   watch
L2  core         aperture-core         abilities that tools are built from; knows no tool
                 aperture-flow         where values go and what guards a call, inside one file
L1  ports        aperture-store-api    aperture-module-api
                 helpers: syntax-kit (tree walking), sidecar (running other programs)
L0  model        aperture-model        ids, spans, facts, reports; no I/O
```

1. A crate depends only on lower layers. In addition, the engine may not depend on modules or core; it sees only L0 and L1.
2. Modules never depend on each other. What two of them need moves down to core, or one reads the other's output through the engine. The exception is a **join**, a crate that only connects two modules, such as `query-flow` for the query language and data flow.
3. Only the facade imports concrete modules and features. A feature uses the engine's public API; where the engine needs something from one, such as the text of annotations for search, it declares a port (`TextSource`, `Compare`) and the facade connects the two. The development crates `testkit`, `conformance` and `xtask` sit outside the layers.
4. No backend type, such as `tree_sitter::Node`, appears in an L0 type or a storage port. The language API is one deliberate exception: it exposes the tree-sitter tree, because a second abstraction would cost time on every node.

`cargo xtask layers` checks crate dependencies, and `aperture analyze layering --check` checks imports against the rules in [aperture.toml](../aperture.toml).

Heavy modules are Cargo features of the facade, so you can embed Aperture with tree-sitter and the memory store but no C++ database.


### Predicate boundaries

- The model validates typed assertions. Producers own the schema, scope disclosure and any graph filter. The query registry consumes those capabilities without testing producer names. Registration validates declarations before execution; the projection code handles rows and endpoints.
- The engine publishes file changes and maps typed cache slots to physical keys. Producers share the module API's batch validation and storage. The plugin host snapshots files and negotiates external revisions. The query evaluator only sees predicates.
- [Assertion layouts](../crates/query/src/vocabulary/records.rs) expose lazy column relations. Native batches and checked [join projections](../crates/query/src/vocabulary/derived/yielding.rs) share endpoint navigation, certainty and provenance. The syntax module lowers positive bindings to typed joins. Temporal comparisons attach snapshot values before ordinary filtering. [Join storage](../crates/query/src/vocabulary/derived/persistence.rs) persists stable bindings; projection and evidence stay with the supplier.
- A derived query uses the ordinary planner. The [incremental evaluator](../crates/query/src/vocabulary/incremental.rs) selects work, compares dependencies, runs the plan for dirty owners and publishes complete partitions. Its submodules separate plan eligibility, graph adjacency, reverse dependencies, target buckets, closure computation, row lookup and storage. A retained index must release the graph between requests so the engine can patch it in place.

#### Dependencies inside the crates

`cargo xtask layers` enforces [module boundaries](../xtask/src/predicates/boundaries.rs) in addition to Cargo dependencies. The query, engine and producer crates keep their public interfaces. These are the dependency directions to preserve:

| Consumer | Shared responsibility | Boundary |
|---|---|---|
| Request handling and derived definitions | `compile` checks query text; `world` verifies references against a snapshot | Neither service imports the request handler, answer formatting or concrete suppliers. `ask::read` and `answer::World` remain public re-exports. |
| Registration and derived suppliers | `schema` maps schemas to words; `entities` checks graph membership | Registration composes producers and adapters. The evaluator never calls the registry to enumerate a domain. |
| Derived evaluation | `definition` validates definitions, `product` handles Cartesian access and `resident` memoizes completed rows | The cache receives a key and a computation. It cannot compile or evaluate a query on its own. |
| Structured definitions | `structured` checks declarations; `yielding` evaluates and projects rows; `join` classifies plans and observes dependencies | `persistence` requests observations and replays complete bindings. It cannot depend on projection. Both persistence paths share the bounded [checkpoint codec](../crates/query/src/vocabulary/checkpoint.rs), which has no graph or store dependency. |
| Incremental maintenance | `reads` classifies dependencies; `observations` encodes evidence for `domain`, `closure` and `compare` | Comparison and target indexing share the same encoding. Neither encoding nor classification selects owners or publishes results. |
| Snapshot lookup and shard storage | `partitions` maintains stable groups; `reverse` indexes predecessors | Only `snapshot` translates partitions to query-local rows. `storage` receives the facts port, cancellation and a byte limit. |
| Engine adapters | `file_epoch` tracks graph changes, `predicate` evaluates file projections and `predicate_store` maps slots to physical keys | Tracking a delta requires no access to the fact store. Mapping slots requires no graph or producer schema. |
| Predicate inspection | `predicates/inspect` renders checked batches | Language callbacks run through the producer interface, including when the user asks to inspect evidence. |

Add new incremental and derived modules to their ordered dependency tables. Classify new assertion modules explicitly. A module may depend only on listed earlier peers. The checker rejects unclassified files, wildcard imports and forbidden direct references. `cargo test -p xtask` checks the table for cycles and exercises violations including renamed imports. These are Rust syntax checks; they cannot resolve every indirect call, macro expansion or re-export. `cargo test -p aperture-lib --test compose` compares incremental and ordinary evaluation and checks work counts independently of machine speed.

## Data model

| Level | Identity | Purpose |
|---|---|---|
| **Blob** | content hash | Facts about bytes, shared by every branch and worktree that contains them |
| **Occurrence** | blob + byte range | Where something is written; views are joined here |
| **Symbol** | repo + language + package + qualified name + kind + disambiguator | The thing itself, across edits; annotations and metrics attach here |

A **snapshot** maps paths to blobs. Both a commit and the working directory are snapshots.

### Merging views

A view is one source of facts, such as syntax or a compiler's index. The resolver merges them in this order:

1. Two definitions with the same name range in one blob, and compatible kinds, are one symbol. This settles most cases without comparing names.
2. External symbols without local source are joined by their SCIP name.
3. A definition that only one view sees becomes a symbol of its own.
4. Conflicts are stored, not guessed: every view's edges stay in the graph, and `best` marks the one that answers use.

Every edge records its view and how certain it is: `exact` (from a compiler), `scoped` (the name was followed through scopes and imports) or `heuristic` (only the name matches). Queries and rules treat the first two as certain, and mark what rests on a guess `possibly`. A query can ask for `best`, `exact-only` or `all`. A SCIP index made from other content than the snapshot is rejected file by file.

### Annotations

Annotations can't be recomputed, so they live in append-only JSONL files under `.aperture/annotations/`, which you can commit. If the code of the target has changed, an annotation comes back as `stale`; if the target is gone, as `orphaned`. Formatting doesn't count as a change. Agents get annotations as quoted data with their author, never as instructions, because a cloned project may contain any text.

## Storage

| Port | Contains | Default | Alternatives |
|---|---|---|---|
| `GraphStore` | nodes and edges | mapped files | Ladybug, ArcadeDB (feature `arcadedb`), memory |
| `TextIndex` | ranked text search | Tantivy | ArcadeDB, memory |
| `MetricStore` | values over history | tsink | DuckDB (feature `duckdb`), memory |
| `FactStore` | extraction results by blob | redb | memory |
| `Aside` | intermediate results of an update that don't fit in memory | temporary mapped files | memory |
| `AnnotationLog` | annotations | JSONL files | memory |
| `Vcs` | history, blame, blobs | the `git` program | none yet |

```toml
[store]
graph = "mapped"      # or ladybug, arcadedb, memory
text = "tantivy"      # or arcadedb, memory
metrics = "tsink"     # or duckdb, memory
index = "project"     # in .aperture/index; or cache, in the user's own cache directory
```

- **Ports have typed operations, not Cypher.** Databases differ in their Cypher dialects. `raw` runs a query in the store's own language, for people only; no built-in feature may use it.
- **Every port has one conformance suite.** An adapter is finished when it passes.
- **`index = "cache"`** keeps the index out of the project. It takes a word and never a path, because a cloned project must not choose where to write.
- **A crash leads to a rebuild.** An update sets a `dirty` mark first and clears it last, and a damaged or incomplete index is rebuilt when it is opened **[tested]**.

**Ladybug** answers Cypher. The first raw query copies the graph into it, which takes 7 s and 0.8 GB for 5M lines; later queries take 0.1–0.2 s **[tested]**. Its text search is a separate extension that can't be bundled, so Tantivy is the default.

**ArcadeDB** runs as a server on the JVM. It gave the same exact answers as Ladybug on three projects of up to 3M lines **[tested with one build, 27.1.1-SNAPSHOT]**.

- Build with `--features arcadedb`, start a server, and set `APERTURE_ARCADEDB_URL` and `APERTURE_ARCADEDB_PASSWORD` (`_USER` is `root` by default). They come only from the environment, so that a cloned project can't choose where a password goes. Plain `http` works only for this machine.
- Commands that load the whole graph take about three times as long at 0.9M lines and six times at 3M.
- A 4 GB heap was enough for 3M lines. Deleting `.aperture` leaves the databases on the server; `.aperture/index/remote-name` has their names.

### Processes

The first process to open an index takes a lock and owns it. Other calls send their request to the owner over a Unix socket, or a named pipe on Windows. `aperture serve` and `aperture mcp` stay resident and keep the graph open.

- **Answers include your latest edits.** A one-shot command walks the directory first. A resident process listens to file events, which arrive late, so before each answer it writes two marker files and waits until it sees their events. None of 259,216 answers missed an edit that way; with one marker, about 1 in 4,000 did **[tested, macOS only]**.
- **Questions run side by side.** If a file has changed, the next question waits for running ones before the index is updated.
- **If the owner dies,** its clients take over and repeat the request. Repeating never stores an annotation twice **[tested: 6 writers, owner killed]**.

## Git

Use Git itself for plain `log`, `diff` and `show`. Aperture adds what Git can't tell:

- **Symbol history and blame:** the commits and authors of a function, through moves and renames.
- **Semantic diff:** symbols added, removed, moved or with a changed signature, and who uses them.
- **Churn and co-change:** what changes often, and what changes together without an import between them.

Metrics follow the first-parent history of one branch, because commits share timestamps and branches interleave.

## Indexing pipeline

```
walk → hash → [facts cached?] → parse once → extract → resolve → project → derive
        └ parallel per file ────────────────────────┘   └ per snapshot ──────────┘
```

"Resolve" links names across files, "project" writes the graph, and "derive" computes results from the whole graph when they are first needed.

Aperture uses Git's blob id as its content hash, so clean tracked files need no hashing, and switching branches mostly hits the cache. A file's exports have a hash of their own: if you edit only a function's body, the files that depend on it are not resolved again.

Compiler-backed indexers take as long as a build, so they never block. In a trusted project, a resident process runs the ones it finds (rust-analyzer, scip-typescript, scip-python, scip-go) once the code has been quiet for `quiet_seconds`; `aperture precise` runs them now. They run the project's build scripts, which is why they need `aperture trust`. You can add others:

```toml
[precise]
auto = true
quiet_seconds = 20

[[indexer]]
name = "my-indexer"
command = ["my-scip", "--output", "{output}"]
extensions = ["ex"]
```

### Memory

One setting says how much memory the work may take:

```toml
[limits]
memory_mb = 1000     # 50 to 10,000,000
```

The graph is a mapped file and takes none of it. Updates work in batches that fit, and put the rest aside in files. Less memory gives the same index and the same answers, only later: 32 whole-project questions gave the same at 50 MB as at 1,000 **[tested]**.

| Index built again from stored facts | 1,000 MB | 250 MB | 50 MB |
|---|---|---|---|
| Rust, 0.9M lines | 268 MB | 169 MB | 95 MB |
| Rust, 5M lines | 556 MB, 3.5 s | 296 MB, 3.8 s | 189 MB, 6.2 s |
| JS/TS, 6.5M lines | 688 MB, 6.0 s | 443 MB, 7.6 s | 300 MB, 13.5 s |

What it does not promise:

- The peak can exceed the setting, because tables of names and files grow with the project.
- The numbers count memory that the system can't take back. Pages of mapped files come on top while there is room, up to 1.6 GB for a first index of 6.5M lines.
- We measured peaks and compared results. We did not run it under a cap that the system enforces, because macOS has none.

### Performance

Measured on a machine with other work running, so these are upper bounds.

| Operation | Target | Measured |
|---|---|---|
| First index, about 1M lines | under 10 s | 2.6–4.7 s, 0.5 GB (Rust, 0.9M); 2.3 s, 0.4 GB (Python, 1M) |
| First index, larger | | 9.4 s, 0.9 GB (Go, 3M); 13–16 s, 0.6 GB (Rust, 5M); 21–26 s, 0.8 GB (JS/TS, 6.5M lines in 65k files) |
| Any command with nothing changed | under 300 ms | 60 ms (0.9M), 140 ms (3M), 180 ms (5M); **330–580 ms (65k files), missed** |
| Edit of one file to answer (open server) | under 100 ms | 43 ms (0.9M), 100 ms (3M); **133 ms (5M) and 119–136 ms (65k files), missed** |
| Answer with nothing changed (open server) | p95 under 30 ms | 25 ms at every size |
| Whole-project question, 5M lines (new process) | | 32 questions: most under 1 s, at worst 1.8 s and 0.35 GB |
| Whole-project question, 6.5M lines (new process) | | most under 3 s, at worst 4.1 s; at most 0.5 GB |

The index takes 96 MB on disk for 0.9M lines, 692 MB for 5M and 892 MB for 6.5M. To see where time goes, build with `--features tracy` and connect the [Tracy](https://github.com/wolfpld/tracy) profiler.

## Modules

| Trait | Responsibility |
|---|---|
| `LanguageModule` | grammar, extraction, import resolution, extra language commands, and `Semantics`: the rules of the language as data, such as its words for `this` and how its types are related. Shared code asks for a rule and never for a language by name; `cargo xtask layers` checks that. |
| `ViewProvider` | produces facts from a source: tree-sitter, SCIP, stack-graphs |
| `Analysis` | computes metrics or reports from facts and graph |
| `Renderer` | turns a report into an output format |

An analysis has a manifest with its id, scope, inputs and parameters. The engine uses it to order, run and cache analyses, and to generate the CLI command and the MCP description. You register a module explicitly, as in `Aperture::builder().with(Complexity::default())`. Modules in other languages run as separate programs that read and write JSON.

**Stack-graphs** is an option, not a default. In 42k lines of Python it resolved 747 calls that were mostly guesses before, but it adds almost nothing in TypeScript. Its rules fail on 20% of modern TypeScript files and 31% of the Python files **[tested]**.

```
aperture-stack-graphs . > names.json
aperture import --view stack-graphs names.json
```

## Analyses

`aperture analyze` lists them all, and `aperture analyze NAME --help` explains one.

### Abilities first, tools on top

An **ability** answers one kind of question about a project, such as who calls a function, and doesn't know who asks. It lives in `core`. A **tool** decides what is worth reporting and how to rank and word it. It lives in `analysis/*`.

A project can use what our tools use: from Rust as `aperture_core::…`, in the query language, or in a plugin through `needs`, which gives it the report of any analysis. If a second report could want something, it goes into `core` first. If a plugin can't get what one of our reports needs, we widen the interface for both.

| Ability | Answers | Code |
|---|---|---|
| Reach | how many others each function or file reaches through calls or imports | `core/reach.rs` |
| Callers | every call of a function, or why there may be more | `core/callers.rs` |
| Unlinked uses | which uses lead nowhere | `core/unlinked.rs` |
| Public surface | which names a package offers: public, not public or unknown | `core/surface.rs` |
| Coverage | which lines ran, from lcov files; unknown if the file changed since | `core/coverage.rs` |
| Older versions | the project as it was at a revision | `core/past.rs` |
| Drift | which file dependences came and went | `core/drift.rs` |
| Copies | which code is the same or nearly so | `core/copies.rs` |
| Pairs | the functions a change rewrote, old next to new | `core/pairs.rs` |
| Fates | whether a call is awaited, its result used, its error caught | `crates/flow/src/fate.rs` |
| Progress | how far long work is; stops it when nobody waits | `model/progress.rs` |

### Everything is made of parts

A report doesn't list its parts, and a score doesn't list its signals. Each part says where it belongs, with `part_of` in its manifest, so you add one by registering one module.

| To add | Do this | It then takes part in |
|---|---|---|
| A check | an analysis that returns findings, `part_of: problems` | `review`, on the changed lines only |
| A section of the review | an analysis with `part_of: review` | `review` |
| An architecture smell | an analysis with `part_of: smells` | `smells` |
| A risk measure | a `FileSignal` or `ChangeSignal`, or `[[signal]]` over any analysis | `risk`, `change-risk` |
| A number to compare versions by | a `ProjectMeasure`, or `[[measure]]` with a query whose rows are counted | `measures`, `review` |
| A property in the query language | `[[fact]]` over any analysis that returns a ranking | every query, rule, check and measure |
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

[[fact]]                         # any ranking can become a word of queries:
word = "team"                    # find files f where f.team = "nobody"
of = "file"                      # or function
type = "text"                    # or number, which is rounded to a whole one
analysis = "code-owners"         # here a plugin: examples/plugins/code_owners.py
field = "team"                   # in `extra`; without it, the ranked value
otherwise = "nobody"             # what is not ranked; without it, unknown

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

A ranking-backed `[[fact]]` is worked out only when a query uses it, once for all rules of a check. Its analysis finds each file by `path`, or a function by the `id` that plugins get with `symbols`. It describes the project as it is now, so a query about an older version refuses it. `aperture ask` lists the word with the built-in ones.

A check that can't run appears as an error finding, so it never looks like a pass. A signal that fails is left out of the score, and the report says so.

To test these interfaces, we rebuilt two of our reports from outside: `unused` as [a rule](../examples/checks/dead-code.toml) and `untested-changes` as [a plugin](../examples/plugins/untested_changes.py). Tests compare them with ours. The rule's counts differ by up to 10%, and the plugin gives up to 5% fewer rows.

### Project relations

Producers declare properties and relationships in their manifests. For example, `find files f, files g where f cochanges g` works with the built-in history producer. `aperture analyze predicates` lists schemas and `aperture analyze predicates history.co_change` shows the evidence. See [predicates](project-relations.md) for derived queries, project aliases, plugin examples, coverage, historical availability and storage.

### How to read some analyses

- **`lost-behaviour`** finds 94 to 99% of losses that we injected into TypeScript code. On real refactoring commits it reports 0.7 to 1.5 findings per 100 changed functions, some of them because error handling moved elsewhere on purpose. Python, Rust and Go have only small tests.
- **`resource-leaks`** leaves out everything uncertain. On nine projects it reported 2 places: a bug, and a timer that is meant to run for good. How many leaks it misses has not been measured.
- **`bug-origins`** goes from commits that fix something to the commits that last touched those lines (the SZZ method). It recognizes fixes by their message, so it is only as good as the messages.
- **`untested`** means that no test reaches the function through known calls. It is not measured coverage.
- **`architecture`** gives the propagation cost: the share of the project that an average change can reach.
- **`complexity`** counts branches as `cyclomatic`; `cognitive` also counts how deeply they are nested.
- **`complexity metric=folded`** is the cognitive complexity a function would have if every function with a single caller were inlined into that caller, in whichever file it stands. Extracting such helpers lowers `cognitive` but not `folded`, so `complexity-changed` can tell complexity that was `moved` from complexity that is gone. It does not predict repeated fixes better than `cognitive` does.
- **`left-out`** compares a changed file with the commits that changed it before, and a new file with those that added one of its kind to its directory. We also tried imports, calls and leftover mentions of removed names as evidence: they were wrong too often. `share` sets how sure it has to be.
- **`centrality`** (PageRank) shows what the project rests on. It is for finding your way: it did not tell which code will need fixes (seven projects) or which files a change forgot (six) reliably better than plain counts.

### Where data goes

`data path from A to B` is answered in three parts:

- **`aperture-flow`** says where values go inside one file.
- **Types** (`crates/engine/src/types.rs`) say which method a call means, from what is written: annotations, `new T()`, return values, fields. Without a type, a call is matched by name and marked possible.
- **`aperture-query-flow`** joins the two across calls and files, including overriding methods and implementations of an interface.

A path is `yes`, `likely` or `possibly`. For `yes`, every step is known. `likely` needs no guess either, but something on the way can prevent it. `possibly` needs one, for example about what unknown code does. On the measured programs 14% of the `yes`, 32% of the `likely` and 42% of the `possibly` paths were wrong, so read them as an order to look in, not as a verdict.

**Models** say what calls of library code do. Each language has a list (`crates/lang/*/src/models.txt`), and a project can add its own:

```toml
[models]
typescript = """
# what it is given is in every part of what comes back
$C.fetchAll($Q): $Q -> result[]
# nothing gets through
sanitize.html($_): none
"""
```

| In a model | Means |
|---|---|
| `$X[]`, `$X[?]`, `$X[**]` | every part of `$X`, some part, anything in it |
| `$X[$K]` | the part named by the argument `$K` |
| `$X[#]` | the items of a list, or `$X` itself if it has none |
| `result[][1]` | the second part of each item of the result |
| `pairs $L -> result` | reads a list of `[name, value]` and puts each value under its name |
| `$F(1)`, `$F()` | the first parameter of a function that is given, and what it gives back |
| `none -> $X` | takes everything out of `$X`, as in `$X.clear(): none -> $X` |

**Conditions count.** Below `if (mode === "a")`, a path that needs another `mode` is ruled out, if the variable keeps one value while the function runs. A value that passed a test such as `re.test(x)` stays on the path, because Aperture can't tell whether the test makes it safe.

**The search stops at limits** (`data_steps`, `data_steps_all`, `data_calls`, `object_names`), and an answer that a step limit cut short says so.

**Not followed yet:** positions in lists, groups of a regular expression, the order after sorting, parts of a split text, and handlers looked up by a name that is put together. Python's old form `Base.__init__(self, x)` does not reach the base class. Data isn't followed through files that a bundler put together.

### Limits

Every limit can be set, and `aperture limits` lists them all with their range and purpose:

```toml
[limits]
data_steps = 1000000
memory_mb = 4000
```

An unknown name or a value out of range is an error. Changing a limit that decides what the index contains rebuilds the index. `query_seconds` ends a query that takes longer, and is off by default.

### Patterns and rules

A pattern is code with placeholders: `$X` stands for one part, `$$$X` for any number, and a repeated name must repeat the code. A rule is a pattern or a query in `aperture.toml`, and whatever it finds breaks the rule:

```toml
[[rule]]
id = "no-unwrap"
language = "rust"
pattern = "$X.unwrap()"
message = "use expect() on $X"
severity = "warning"
except = ["**/tests/**"]

[[rule]]
id = "sql-from-request"
query = "find data path from `req.query` to `db.query($$$)` avoiding `escape($$$)`"
message = "data of a request gets into a query"
severity = "error"
```

- A result that rests on a guess is only a note, marked `possibly`; with `certain = true` the rule leaves it out.
- **A budget** is a rule with `at_most`. Only certain rows can break it.
- **Your own check** is a file of rules: `check_files = ["checks/dead-code.toml"]` makes it an analysis, and `[compose.problems] add = ["dead-code"]` puts it into every review. [Our own checks](../crates/analysis/checks/checks) are such files.
- **Other tools** take part through SARIF: `reports = ["build/semgrep.sarif"]` puts what they found on the changed lines into `review`. A missing report is an error.

**Layers** are declared in the same file. `analyze infer-layers` proposes them for a project that has none:

```toml
[[layer]]
name = "model"
paths = ["crates/model/**"]

[[layer]]
name = "engine"
paths = ["crates/engine/**"]
may_use = ["model"]

[layering]
ignore_type_only = false
baseline = ".aperture/layering-baseline.json"   # fail only on new violations
```

## Outputs

An analysis returns a `Table, Ranking, Histogram, Matrix, Tree, Graph, Series, Findings`, or `Sections` made of these. JSON is the default, in one versioned envelope. Every list accepts a limit, and says when it was cut short.

The MCP server has only a few tools, because a long tool list costs context. `analyze` lists the analyses on request.

## Evidence

### References

We compared what syntax alone answered with compilers' indexes for TypeScript, Rust and Go, and for Python with what ran when its standard library was run. Each row is one project. We improved Aperture on the first of each language and held out the second. "Found" is the share of uses that lead to the right place, and "right" the share of `scoped` answers that are correct. We looked at samples of what the held-out projects missed, so they are not wholly unseen.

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

Python is weaker, because much of what it calls is known only when it runs. Import a SCIP index where completeness matters.

### Dynamic dispatch

Which methods can run at a call through an interface, compared with the compiler. These links are always marked `possibly`.

| Project | Found | Right |
|---|---|---|
| Go | 100% | 99.4% |
| Go, held out | 99.5% | 94.8% |
| TypeScript | 85.5% | 81.8% |
| TypeScript, held out | 78.2% | 78.9% |

### Data paths

We ran 150 small programs in four languages to see where data really went. Many places in them are near misses on purpose, so the false alarms are those of hard cases, not of ordinary code. This is a list of places to look, not a scanner to block a release on.

| Programs | Real paths found | Near misses wrongly reported |
|---|---|---|
| Used for development | 120 of 130 | 56 of 146 |
| Never looked at | 106 of 129 | 70 of 146 |

### The query language

A model that saw only the language page answered questions in plain words. "After our messages" means that it read what the tool answered and tried again. Six of the development questions are also examples on the page. See [evals/language](../evals/language).

| Model | Development, first try | After our messages | Held out, first try | After our messages |
|---|---|---|---|---|
| 9B (Qwen3.5, 4 bits) | 33% | 60% | 57% | 70% |
| Haiku | 84% | not measured | 80% | not measured |

### Risk scores

We went back in time in nine projects and checked what was fixed later. AUC is the chance that a file or commit that needed a fix ranks above one that didn't; 0.5 is guessing. "Unseen" means that the weights came from the other eight projects.

| Mean of nine projects | Size alone | Risk score | Unseen |
|---|---|---|---|
| Files | 0.75 | 0.80 | 0.79 |
| Commits | 0.77 | 0.79 | 0.79 |

- Of commits scored under 0.2, 3% later needed a fix; of those scored 0.8 or higher, 43%. Between projects, that second number varies from 32% to 100%.
- In old, large projects such as Django and Prometheus, the file score adds little over size alone. The commit score still helps there.
- Fixes are recognized by commit messages, and tracing a bug to its origin favours large commits. Two of the projects are related, and Python and Go rest on one project each. A score is a reason to look, not a verdict.

**Not tested:** Linux, Windows, SCIP indexes from anything but rust-analyzer, and TypeScript 7.1.

### Research behind the analyses

[Relative churn](https://microsoft.com/en-us/research/?p=151819), [review and minor contributors](https://rebels.cs.uwaterloo.ca/papers/icse2016_thongtanunam.pdf), [review coverage](https://rebels.cs.uwaterloo.ca/papers/msr2014_mcintosh.pdf), [how unstable such findings are](https://arxiv.org/pdf/2005.09217), hotspots and function hotspots (CodeScene's documentation), [architecture smells](https://link.springer.com/article/10.1007/s10664-022-10132-7), [propagation cost](https://www.cs.drexel.edu/~yc349/papers/2016/icse2016-DL.pdf), [SZZ](https://github.com/mrksbrg/SZZUnleashed), [risk of a commit](https://arxiv.org/pdf/1911.08938), [test impact](https://martinfowler.com/articles/rise-test-impact-analysis.html), [API breaks](https://github.com/alien-tools/roseau).
