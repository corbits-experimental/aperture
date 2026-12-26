---
name: aperture
description: Answers questions about a codebase with the `aperture` command, from an index of the code and its git history. Use it first, before grep, git or reading files, for any question about code (where it is, who calls or uses it, how it came to be, what is in a file, every place with some pattern), about a change since a branch or commit (what is different, better or worse, how risky, what breaks, tests to run, forgotten files, lost error handling, new or removed copies and imports), or about the whole project (size, languages, libraries, layers, circular imports, dead, copied or complex code, resource leaks, missed cancellation, risky files, commits that caused bugs, ownership). For Rust, TypeScript, JavaScript, Python and Go.
---

# Aperture

`aperture` is an installed program: run it by that name, in the project. There is nothing to build or set up, because each command updates the index by itself. Add `-f text`, because the default is long JSON. Use only commands, options and properties that you see here or in `--help`, and write an `ask` query only if nothing else below fits.

## About some code

NAME is `load`, `Cart.total` or `src/cart.ts#load`.

| Question | Command |
|---|---|
| Who calls it; what does it call | `aperture callers NAME`; `aperture callees NAME` |
| Every use of it | `aperture refs NAME` |
| Where is it, what is it | `aperture symbol NAME` |
| Where is some topic or word | `aperture search "WORDS"` |
| What is in a file | `aperture outline FILE` |
| What does a file import; who imports it | `aperture deps FILE`; `aperture deps FILE --reverse` |
| What does a directory use | `aperture deps DIR` |
| What exactly does one directory use of another | `aperture deps DIR OTHER_DIR` |
| The chain of calls from one to another | `aperture ask 'find call path from "NAME" to "OTHER"'` |
| What breaks if I change it | `aperture analyze impact NAME` |
| Where else is code shaped like it | `aperture analyze similar NAME` |
| Every place with code of this form | `aperture pattern 'fetch($$$)'` |
| How did it get this way; who wrote each line | `aperture history NAME`; `aperture blame FILE` |

## About a change

REV is the branch, tag or commit you were asked to compare with: for "since `v2`" it is `v2`. If you were given none, take `main`.

| Question | Command |
|---|---|
| Everything about the change | `aperture review REV` |
| What moved, or was renamed, added or removed | `aperture diff REV` |
| Better or worse than before, in numbers | `aperture review REV --only measures` |
| How risky it is | `aperture review REV --only change-risk` |
| What breaks for users of the package | `aperture review REV --only api-changes` |
| Which tests to run | `aperture review REV --only affected-tests` |
| Changed code without tests | `aperture review REV --only untested-changes` |
| What else it affects | `aperture review REV --only change-reach` |
| Functions that got harder or easier to read | `aperture review REV --only complexity-changed` |
| Copies it added; copies it removed | `aperture review REV --only new-copies`; `… --only copies-removed` |
| Imports that came or went | `aperture review REV --only imports-changed` |
| Files that pull in much more code now | `aperture review REV --only reach-grew` |
| Error handling or `await` that got lost | `aperture review REV --only lost-behaviour` |
| Files that were forgotten | `aperture review REV --only left-out` |

Only `review` takes `--only`.

## About the whole project

Run `aperture analyze NAME`:

| Question | NAME |
|---|---|
| Size and languages | `inventory` |
| Overview for a newcomer | `map` |
| What everything rests on | `centrality` |
| Which directories and packages are used by which | `dependencies` |
| Which directories others lean on | `coupling` |
| Circular imports, and which one to cut | `cycles view=cuts` |
| Layers that the code has | `infer-layers` |
| How tangled it is, how far a change spreads | `architecture` |
| Structural weak spots | `smells` |
| Files in the wrong directory | `communities` |
| Files that alone connect two parts | `bridges` |
| Functions that are hard to follow | `complexity` |
| Copied code | `clones` |
| Dead code | `unused` |
| Risky code without tests | `untested` |
| Parameters that are always the same | `constant-parameters` |
| Listeners and timers never stopped | `resource-leaks` |
| Aborts that can be missed | `stale-abort-check` |
| Allocations in loops | `allocation` |
| TODO and FIXME comments | `markers` |
| Files likely to have bugs | `risk` |
| Complicated files, or functions, that keep changing | `hotspots`, `function-hotspots` |
| Commits that caused bugs | `bug-origins` |
| Files that change together | `co-change` |
| Code that one person knows | `ownership` |
| What Aperture did not understand | `doctor` |

`aperture analyze "words"` searches them all. `aperture analyze NAME --help` lists the parameters, which you write as `name=value`.

## Anything else: `ask`

For code with certain properties, or the way from one thing to another:

    aperture ask 'find functions f where f.exported and f.lines > 100 sort by f.lines show f, f.lines'
    aperture ask 'find functions f where f in "src/api" and f calls+ "query" and not tests calls+ f'
    aperture ask 'find functions f where count(functions g where g calls f) >= 10'
    aperture ask 'find functions f where f.name like "get*" and `eval($$$)` in f'
    aperture ask 'find data path from `req.body` to `db.query($$$)`'

- Clauses in this order: `find`, `where`, `group by`, `sort by` (greatest first), `limit`, `show`.
- Names and paths in double quotes, code in backticks, the whole query in single quotes.
- Verbs have no dot: `f calls g`, `f uses g`, `f imports g`. `+` is any number of steps. For none: `nothing calls f`.
- Text: `=` or `like "*part*"`. Mixing `and` with `or` needs parentheses.

If a query is refused, the message says what to write. `aperture ask` alone prints the whole language, so read that before you write any other kind of query.

## The answer

- `possibly`, `guessed` and `heuristic` mean it is not certain, so check the code.
- `next:` is the command that goes one step further.
- A cut-off list says how many are missing: add `-n 500`, or `limit 500` in a query.
