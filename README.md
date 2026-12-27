# <picture><source media="(max-width: 640px) and (prefers-color-scheme: dark)" srcset="docs/assets/aperture-mobile-dark.png"><source media="(max-width: 640px)" srcset="docs/assets/aperture-mobile-light.png"><source media="(prefers-color-scheme: dark)" srcset="docs/assets/aperture-dark.png"><img alt="Aperture — code intelligence for humans and AI" src="docs/assets/aperture-light.png" width="100%"></picture>

## ⚠️ WARNING: Here be dragons 🐉
This is a highly volatile and unstable codebase that's still being molded. It already yielded great results and you're welcome to use it, but expect breaking changes often. Also, the prose is still generative, and while it has been deslopped, it might still read weird or be confusing. 

Code intelligence for agents and people: a Rust library, a command line tool and an MCP server over one index.

## Get started

### With an AI agent

Paste this into your agent, in the project you want it to know:

```text
Install Aperture, a code intelligence tool, and learn to use it:

1. Run `cargo install --locked aperture-code`. It installs a program named `aperture` and takes several minutes, so run it in the background or with a long timeout. It needs Rust 1.91 or newer and a C++ compiler; if one is missing, ask me before you install it.
2. Run `curl -fsSL --create-dirs -o SKILLS/aperture/SKILL.md https://raw.githubusercontent.com/corbits-experimental/aperture/main/skills/aperture/SKILL.md`, where SKILLS is your folder for personal skills: `~/.claude/skills` for Claude Code, `~/.codex/skills` for Codex. If you have no such folder, save it as `.aperture-skill.md` in this project instead, and add a line to AGENTS.md that says to read it before answering questions about the code.
3. In this project, run `aperture index`. It reads the code in seconds and then the Git history, which can take minutes, so run it in the background or with a long timeout too. If it is stopped, run it again: it goes on from there.
4. Read the file from step 2, then run `aperture analyze architecture -f text` and tell me in a few sentences what it says.
```

The skill tells the agent which command answers which question, and how to write a query for the rest.

### By hand

You need [Rust](https://rustup.rs) 1.91 or newer and a C++ compiler.

```bash
cargo install --locked aperture-code
```

Then, in any project with Git, index it once. The code takes seconds and a long history minutes; to stop it loses nothing. Later commands keep the index up to date.

```bash
aperture index
```

```bash
aperture map -f text                      # what is in this project
aperture callers chargeCard -f text       # who calls a function
aperture review main -f text              # what your branch changes, and what to look at
aperture ask 'find functions f where f.lines > 80 sort by f.complexity desc limit 10'
```

`aperture --help` lists the commands by what they answer. With `--auto-index`, or `auto_index = true` in `aperture.toml`, a project without an index gets one at the first question.

### To work on Aperture itself

```bash
git clone https://github.com/corbits-experimental/aperture.git
cd aperture
cargo test --workspace
cargo run --release -p aperture-code -- outline crates/cli/src/main.rs
```

[Architecture](docs/architecture.md) says how the crates are layered; `cargo xtask layers` checks it. Every fix comes with a tiny program that shows the fault: see [conformance](conformance/README.md).

## What it does

`aperture index` builds the index in `.aperture/`, once; every later command brings it up to date before it answers. Output is JSON, or `text`, `markdown`, `csv`, `mermaid`, `dot`, `svg` or `sarif` with `-f`; `ask` answers in `compact`, plain rows for agents.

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

Rust, TypeScript, JavaScript, Python and Go are understood. Every reference says how certain it is: `exact` (from a compiler), `scoped` (names followed through scopes and imports) or `heuristic` (a guess from the name). [This table](conformance/TABLE.md) shows, feature by feature, how the answers compare with those of the compilers and of Git, and what is still missing.

**For agents:** `claude mcp add aperture -- aperture mcp`, or run `aperture mcp` from any MCP client. Several sessions can share one project. In a project you trust (`aperture trust`), the server also runs precise indexers in the background when the code has been quiet for a while.

**Large projects:** 5M lines are indexed in about 15 s, and each later question takes a fraction of a second to a few seconds. The graph is a mapped file, so it may be larger than memory. `memory_mb` under `[limits]` in `aperture.toml` says how much the work may take (1,000 unless set); less gives the same answers, later. See [Memory](docs/architecture.md#memory) for what that does and does not promise.

**As a library:** see [crates/lib](crates/lib/src/lib.rs). Without default features it needs no C++ database.

**To extend it:** a plugin is any program that reads and writes JSON: [an analysis](examples/plugins/todo_count.py), [a check in every review](examples/plugins/risky_words.py) or [a risk signal](examples/plugins/late_commits.py). Our own reports use nothing that you cannot: [`unused` as a rule](examples/checks/dead-code.toml) and [`untested-changes` as a plugin](examples/plugins/untested_changes.py) are rebuilt from outside, and tests compare them with ours. `[compose.…]` in `aperture.toml` chooses which checks, sections and signals a project uses; see [Everything is made of parts](docs/architecture.md#everything-is-made-of-parts). `aperture.toml` declares layers, plugins and storage, and a running server takes up changes to it; [Aperture's own](aperture.toml) is an example.

More: [architecture](docs/architecture.md), [plan and status](docs/build-plan.md), [design of the wish list, and what became of it](docs/design-wishlist.md).

**License:** GPLv2 with the [GPLv2-AI exception](GPLv2-AI-Exception.md); see [LICENSE.md](LICENSE.md).
