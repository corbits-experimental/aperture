# <picture><source media="(max-width: 640px) and (prefers-color-scheme: dark)" srcset="docs/assets/aperture-mobile-dark.png"><source media="(max-width: 640px)" srcset="docs/assets/aperture-mobile-light.png"><source media="(prefers-color-scheme: dark)" srcset="docs/assets/aperture-dark.png"><img alt="Aperture — code intelligence for humans and AI" src="docs/assets/aperture-light.png" width="100%"></picture>

## ⚠️ WARNING: Here be dragons 🐉
This is a highly volatile and unstable codebase that's still being molded. It already yielded great results and you're welcome to use it, but expect breaking changes often. Also, the prose is still generative, and while it has been deslopped, it might still read weird or be confusing. 

Code intelligence for agents and people: a Rust library, a command line tool and an MCP server over one index.

```bash
cargo install aperture-code
```

```bash
aperture outline src/lib.rs
```

There is no setup step: the first command builds the index in `.aperture/`, and later ones update it. Output is JSON, or `text`, `markdown`, `csv`, `mermaid`, `dot`, `svg` or `sarif` with `-f`; `ask` answers in `compact`, plain rows for agents.

| To | Use |
|---|---|
| Read code | `outline`, `symbols`, `symbol`, `read`, `comments` |
| Get to know a project | `map`, `map src/engine` (within a budget of tokens), `analyze architecture` |
| Find code | `grep`, `search`, `similar`, `pattern` (code with placeholders: `pattern '$X.unwrap()'`) |
| Ask anything else (experimental) | `ask 'find functions f where f.exported and not tests calls+ f'`; `ask` alone prints the language on one page |
| Follow code | `goto`, `refs`, `callers`, `callees`, `deps`; `deps src/server src/db` says through which names |
| Review a change | `review`, `review main`, `review --only affected-tests`, `review --only api-changes`; [after a refactor](docs/after-a-refactor.md) |
| See if it got better | `analyze measures`, `analyze complexity-changed`, `analyze reach-grew` |
| Judge structure | `analyze layering`, `cycles` (and which import to cut), `communities`, `smells`, `bridges`, `coupling`, `centrality`, `impact`, `complexity`, `untested`, `clones`, … |
| Find what is left over or left open | `analyze unused`, `constant-parameters`, `resource-leaks`, `stale-abort-check` |
| Use measured coverage | `coverage = ["coverage/lcov.info"]` in `aperture.toml`, then `analyze untested`, `review --only unrun-changes` |
| Ask the TypeScript compiler (`aperture trust` first) | `lang typescript any src/server`, `lang typescript type src/a.ts:3:14`, `analyze floating-promises` |
| Hold to your own rules | `[[rule]]` in `aperture.toml`, with a `pattern` or a `query`, then `analyze rules --check`; `at_most = 5` turns one into a budget |
| Take in what other tools found | `reports = ["build/semgrep.sarif"]` in `aperture.toml` puts it into `review` |
| See what was not understood | `analyze doctor` |
| Learn from Git | `history`, `diff`, `blame`, `backfill`, `analyze risk`, `hotspots`, `function-hotspots`, `bug-origins`, `co-change`, `trend` |
| Leave notes for next time | `annotate`, `annotations` |
| Add precision | `precise` (runs rust-analyzer, scip-typescript, scip-python or scip-go if installed), `import index.scip` |

Rust, TypeScript, JavaScript, Python and Go are understood. Every reference says how certain it is: `exact` (from a compiler), `scoped` (names followed through scopes and imports) or `heuristic` (a guess from the name).

**For agents:** `claude mcp add aperture -- aperture mcp`, or run `aperture mcp` from any MCP client. Several sessions can share one project. In a project you trust (`aperture trust`), the server also runs precise indexers in the background when the code has been quiet for a while.

**Large projects:** 5M lines are indexed in about 15 s, and each later question takes a fraction of a second to a few seconds. The graph is a mapped file, so it may be larger than memory. `memory_mb` under `[limits]` in `aperture.toml` says how much the work may take (1,000 unless set); less gives the same answers, later. See [Memory](docs/architecture.md#memory) for what that does and does not promise.

**As a library:** see [crates/lib](crates/lib/src/lib.rs). Without default features it needs no C++ database.

**To extend it:** a plugin is any program that reads and writes JSON: [an analysis](examples/plugins/todo_count.py), [a check in every review](examples/plugins/risky_words.py) or [a risk signal](examples/plugins/late_commits.py). Our own reports use nothing that you cannot: [`unused` as a rule](examples/checks/dead-code.toml) and [`untested-changes` as a plugin](examples/plugins/untested_changes.py) are rebuilt from outside, and tests compare them with ours. `[compose.…]` in `aperture.toml` chooses which checks, sections and signals a project uses; see [Everything is made of parts](docs/architecture.md#everything-is-made-of-parts). `aperture.toml` declares layers, plugins and storage, and a running server takes up changes to it; [Aperture's own](aperture.toml) is an example.

More: [architecture](docs/architecture.md), [plan and status](docs/build-plan.md), [design of the wish list, and what became of it](docs/design-wishlist.md).

**License:** GPLv2 with the [GPLv2-AI exception](GPLv2-AI-Exception.md); see [LICENSE.md](LICENSE.md).
