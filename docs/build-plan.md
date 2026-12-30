# Status and plan

Every milestone of the first plan is built, as of 2026-12-25. [Architecture](architecture.md) describes the result.

The [predicate guide](project-relations.md) describes the nine implementation steps, including the scope of persistence and incremental updates.

## Status

| Milestone | State | Left |
|---|---|---|
| M0 foundations | done | CI; Linux |
| M1 first tool | done | from 5M lines an edit takes 119–136 ms, not under 100 |
| M2 merged views | done | |
| M3 dependencies and analysis | done | |
| M4 annotations | done | |
| M5 history and metrics | done | |
| M6 TypeScript depth | done | TypeScript 7.1 untested |
| M7 plugins | done | |
| M8 stack-graphs | trial done | stays an option; we don't maintain a fork |
| M9 review and team questions | done | risk scores checked on nine projects, only one each in Python and Go |
| M10 everything made of parts | done | |
| M11 wish list | done | shared constants and casts missed their gates and are not shipped; see [what became of it](design-wishlist.md#what-became-of-it) |

**Next, in order of value:** Linux and CI, edits under 100 ms from 5M lines, and a module for pull requests and owners on code hosts.

## What changed from the plan

- Git runs through the `git` program instead of the `gix` library, because that is simpler and respects the user's configuration.
- Python and Go joined the first languages, to test the language interface on more than two.
- Tantivy is the default text index, because Ladybug's can't ship with the binary.
- The graph is now our own mapped file. Ladybug's had to be read into memory for every algorithm, but you can still choose it, and it answers Cypher queries from a copy.
- Reviews, smells and risk scores are put together from registered parts, which plugins can join.
- Programs that a project chooses itself, such as plugins or its TypeScript compiler, run only after `aperture trust`.
- One setting, `memory_mb`, replaces the separate memory limits.

## Working rules

- Change a port only with evidence from a second implementation.
- When you change an extractor, raise its version, so that exactly its cached results are dropped.
- No built-in feature may use `GraphStore::raw`.
