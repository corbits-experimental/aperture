---
name: aperture
description: Answers questions about a codebase from an index, with the `aperture` command. Use it before grep or reading files when you need callers, usages, dependencies, what a change breaks, which tests to run, dead or copied code, circular imports, complexity, risky files, code history, or code with given properties. Works on Rust, TypeScript, JavaScript, Python and Go.
---

# Aperture

Run `aperture` in the project. There is no setup: the first command builds the index and later ones update it. Add `-f text` to anything except `ask`, because the default is long JSON.

Look for your question in the tables first. Write an `ask` query only if it is in none of them. Do not make up commands, options or properties.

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
| What does a directory use; what does it use of another | `aperture deps DIR`; `aperture deps DIR DIR` |
| What breaks if I change it | `aperture analyze impact NAME` |
| Where else is code shaped like it | `aperture analyze similar NAME` |
| Every place with code of this form | `aperture pattern 'fetch($$$)'` |
| How did it get this way; who wrote each line | `aperture history NAME`; `aperture blame FILE` |

## About a change

REV is the branch, tag or commit to compare with, such as `main`.

| Question | Command |
|---|---|
| Everything about the change | `aperture review REV` |
| What moved, or was renamed, added or removed | `aperture diff REV` |
| One thing about the change | `aperture review REV --only PART` |

PART is one of: `measures` (better or worse, in numbers), `change-risk`, `api-changes` (what breaks for users of the package), `affected-tests` (which to run), `untested-changes`, `change-reach` (what else it affects), `complexity-changed`, `new-copies`, `copies-removed`, `imports-changed`, `reach-grew` (what pulls in more code now), `lost-behaviour` (error handling or `await` that is gone), `left-out` (files that were forgotten).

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

`aperture analyze "words"` searches all of them. `aperture analyze NAME --help` lists the parameters, written `name=value`.

## Anything else: `ask`

For code with certain properties, or a way from one thing to another:

    aperture ask 'find functions f where f.exported and f.lines > 100 sort by f.lines show f, f.lines'
    aperture ask 'find functions f where f in "src/api" and f calls+ "query"'
    aperture ask 'find functions f where f.exported and not tests calls+ f'
    aperture ask 'find functions f where count(functions g where g calls f) >= 10'
    aperture ask 'find functions f where f.name like "get*" and `eval($$$)` in f'
    aperture ask 'find call path from "main" to "save"'
    aperture ask 'find data path from `req.body` to `db.query($$$)`'

- Clauses come in this order: `find`, `where`, `group by`, `sort by`, `limit`, `show`. Sorting puts the greatest first.
- Names and paths go in double quotes, code in backticks, the whole query in single quotes.
- Verbs have no dot: `f calls g`, `f uses g`, `f imports g`. A `+` means through any number of steps. For "none", write `nothing calls f`.
- Text is compared with `=` or `like "*part*"`. Mixing `and` with `or` needs parentheses.

If a query is refused, the message says what to write instead. `aperture ask` alone prints the whole language, with every property: read it before you write a query unlike these.

## Read the answer

- `possibly`, `guessed` and `heuristic` mean the link was not certain. Check those in the code before you rely on them.
- `next:` names the command that goes one step further.
- A cut-off list says how many are missing. Raise it with `-n 500`, or `limit 500` inside a query.
