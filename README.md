# <picture><source media="(max-width: 640px) and (prefers-color-scheme: dark)" srcset="docs/assets/aperture-mobile-dark.png"><source media="(max-width: 640px)" srcset="docs/assets/aperture-mobile-light.png"><source media="(prefers-color-scheme: dark)" srcset="docs/assets/aperture-dark.png"><img alt="Aperture — code intelligence for humans and AI" src="docs/assets/aperture-light.png" width="100%"></picture>

## ⚠️ WARNING: Here be dragons 🐉
This is a highly volatile and unstable codebase that's still being molded. It already yielded great results and you're welcome to use it, but expect breaking changes often. Also, the prose is still generative, and while it has been deslopped, it might still read weird or be confusing. 

You can use Aperture as a command line tool, as an MCP server or as a Rust library. It indexes a project's code and Git history, then answers questions about them for people and AI agents.

## Get started

### With an AI agent

Paste this into your agent, in the project you want to ask about:

```text
Install Aperture, a code intelligence tool, and learn to use it:

1. Run `cargo install --locked aperture-code`. It installs a program named `aperture` and takes several minutes, so run it in the background or with a long timeout. It needs Rust 1.91 or newer and a C++ compiler; if one is missing, ask me before you install it.
2. Run `curl -fsSL --create-dirs -o SKILLS/aperture/SKILL.md https://raw.githubusercontent.com/corbits-experimental/aperture/main/skills/aperture/SKILL.md`, where SKILLS is your folder for personal skills: `~/.claude/skills` for Claude Code, `~/.codex/skills` for Codex. If you have no such folder, save it as `.aperture-skill.md` in this project instead, and add a line to AGENTS.md that says to read it before answering questions about the code.
3. In this project, run `aperture index`. It reads the code in seconds and then the Git history, which can take minutes, so run it in the background or with a long timeout too. If it is stopped, run it again: it goes on from there.
4. Read the file from step 2, then run `aperture analyze architecture -f text` and tell me in a few sentences what it says.
```

### By hand

You need [Rust](https://rustup.rs) 1.91 or newer and a C++ compiler.

```bash
cargo install --locked aperture-code
```

Index a project once. The code takes seconds, but a long Git history can take minutes. If you stop it, the next run continues from there.

```bash
aperture index
```

Later commands update the index before they answer:

```bash
aperture map -f text                      # what is in this project
aperture callers chargeCard -f text       # who calls a function
aperture review main -f text              # what your branch changes, and what to look at
aperture ask 'find functions f where f.lines > 80 sort by f.complexity desc limit 10'
```

`aperture --help` lists every command. With `--auto-index`, a project without an index gets one at the first question.

### To work on Aperture itself

```bash
git clone https://github.com/corbits-experimental/aperture.git
cd aperture
cargo test --workspace
cargo run --release -p aperture-code -- outline crates/cli/src/main.rs
```

Read the [architecture](docs/architecture.md) first; `cargo xtask layers` checks that crates respect its layers. Every fix needs a [conformance case](conformance/README.md), a tiny program that shows the fault.

## Commands

Output is JSON unless you choose another format with `-f`: `text`, `markdown`, `csv`, `mermaid`, `dot`, `svg` or `sarif`.

| To | Use |
|---|---|
| Read code | `outline`, `symbols`, `symbol`, `read`, `comments` |
| Get to know a project | `map`, `analyze architecture` |
| Find code | `grep`, `search`, `similar`, `pattern '$X.unwrap()'` |
| Follow code | `goto`, `refs`, `callers`, `callees`, `deps` |
| Review a change | `review main`, `review --only affected-tests`; see [after a refactor](docs/after-a-refactor.md) |
| Judge structure | `analyze layering`, `cycles`, `coupling`, `impact`, `complexity`, `clones`, … |
| Find leftovers | `analyze unused`, `constant-parameters`, `resource-leaks` |
| Learn from Git | `history`, `diff`, `blame`, `analyze risk`, `hotspots`, `co-change` |
| Leave notes for next time | `annotate`, `annotations` |
| Ask anything else (experimental) | `ask 'find functions f where f.exported and not tests calls+ f'`; `ask` alone explains the query language |

`aperture analyze` lists more than 60 ready-made analyses. In `aperture.toml` you can also add your own rules, coverage files and SARIF reports from other tools; [Aperture's own](aperture.toml) is an example.

## Languages and accuracy

Aperture understands Rust, TypeScript, JavaScript, Python and Go, and CSS with the components that use its classes. Each reference is marked `exact` (from a compiler), `scoped` (followed through scopes and imports) or `heuristic` (guessed from the name). The [conformance table](conformance/TABLE.md) compares the answers with those of compilers and Git, and shows what is still missing.

For more `exact` references, `aperture precise` runs rust-analyzer, scip-typescript, scip-python or scip-go if you have them installed.

## MCP server

`claude mcp add aperture -- aperture mcp` adds it to Claude Code; other MCP clients run `aperture mcp`. Several sessions can share one project.

## Large projects

Aperture indexes 5M lines in about 15 s, and most later questions take between a fraction of a second and a few seconds. The index can be larger than memory. To limit how much memory the work may take, set `memory_mb` under `[limits]` (1,000 by default): a lower limit makes answers slower, not different. [Memory](docs/architecture.md#memory) explains what that does and doesn't promise.

## Extend it

[Predicates](docs/project-relations.md) let you query typed properties and relationships, derive new ones in `ask`, and publish them from a [plugin](examples/plugins/build_targets.py). `aperture analyze predicates` lists the available schemas.

A plugin is any program that reads and writes JSON, such as [an analysis](examples/plugins/todo_count.py), [a review check](examples/plugins/risky_words.py) [a risk signal](examples/plugins/late_commits.py) or [a new word for queries](examples/plugins/code_owners.py). The Rust library is in [crates/lib](crates/lib/src/lib.rs); without default features it needs no C++ database.

More: [architecture](docs/architecture.md), [plan and status](docs/build-plan.md), [design wish list](docs/design-wishlist.md).

**License:** GPLv2 with the [GPLv2-AI exception](GPLv2-AI-Exception.md); see [LICENSE.md](LICENSE.md).
