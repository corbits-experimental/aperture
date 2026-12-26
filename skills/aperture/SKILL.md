---
name: aperture
description: Answers questions about a codebase with the `aperture` command. Use it before grep or reading files to find callers, usages, dependencies, what a change breaks, tests to run, dead or copied code, circular imports, complexity, risky files, code history, or code with given properties. For Rust, TypeScript, JavaScript, Python and Go.
---

# Aperture

Run it in the project. The first command builds the index, and later ones update it. Add `-f text` to everything but `ask`, because the default is long JSON. Use only commands, options and properties that you see here or in `--help`, and write an `ask` query only if nothing else below fits.

## Some code

NAME is `load`, `Cart.total` or `src/cart.ts#load`.

- `aperture callers NAME`, `aperture callees NAME`: who calls it, what it calls
- `aperture refs NAME`: every use
- `aperture symbol NAME`: where and what it is
- `aperture search "WORDS"`: where a topic comes up
- `aperture outline FILE`: what is in a file
- `aperture deps FILE`: what it imports; with `--reverse`, who imports it
- `aperture deps DIR`: what a directory uses; `aperture deps DIR DIR2`: what it uses of another
- `aperture analyze impact NAME`: what breaks if it changes
- `aperture analyze similar NAME`: code of the same shape
- `aperture pattern 'fetch($$$)'`: every place with code of this form
- `aperture history NAME`: how it came to be; `aperture blame FILE`: who wrote each line

## A change

REV is the branch, tag or commit you were asked to compare with: for "since `v2`" it is `v2`. If you were given none, take `main`.

- `aperture review REV`: everything about the change
- `aperture diff REV`: what moved, or was renamed, added or removed
- `aperture review REV --only PART` (no other command takes `--only`), where PART is
  - `measures`: better or worse than before, in numbers
  - `change-risk`: how risky
  - `api-changes`: what breaks for users of the package
  - `affected-tests`: which tests to run; `untested-changes`: changed code without tests
  - `change-reach`: what else it affects; `left-out`: files that were forgotten
  - `complexity-changed`: functions now harder or easier to read
  - `new-copies`, `copies-removed`: duplicates it added, or got rid of
  - `imports-changed`: imports that came or went; `reach-grew`: files that pull in much more now
  - `lost-behaviour`: error handling or `await` that is gone

## The whole project

`aperture analyze ID`, where ID is

- `inventory`: size, languages; `map`: overview for a newcomer; `doctor`: what Aperture did not understand
- `centrality`: what everything rests on; `coupling`: directories that others lean on; `dependencies`: which directories use which, and which packages
- `cycles view=cuts`: circular imports, and which to cut; `infer-layers`: layers the code has
- `architecture`: how tangled, how far a change spreads; `smells`: structural weak spots
- `communities`: files in the wrong directory; `bridges`: files that alone connect two parts
- `complexity`: functions hard to follow; `clones`: copied code; `unused`: dead code; `untested`: risky code without tests
- `constant-parameters`: parameters that are always the same; `resource-leaks`: listeners and timers never stopped; `stale-abort-check`: aborts that can be missed; `allocation`: allocations in loops; `markers`: TODO, FIXME
- `risk`: files likely to have bugs; `hotspots`: complicated files that keep changing; `function-hotspots`: functions that do; `bug-origins`: commits that caused bugs
- `co-change`: files that change together; `ownership`: code that one person knows

`aperture analyze "words"` searches them all. `aperture analyze ID --help` lists the parameters, which you write as `name=value`.

## Anything else: `ask`

For code with certain properties, or the way from one thing to another:

    aperture ask 'find functions f where f.exported and f.lines > 100 sort by f.lines limit 20 show f, f.lines'
    aperture ask 'find functions f where f in "src/api" and f calls+ "query" and not tests calls+ f'
    aperture ask 'find functions f where count(functions g where g calls f) >= 10'
    aperture ask 'find functions f where f.name like "get*" and `eval($$$)` in f'
    aperture ask 'find call path from "main" to "save"'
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
