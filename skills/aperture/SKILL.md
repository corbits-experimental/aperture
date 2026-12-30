---
name: aperture
description: Answers questions about a codebase with the `aperture` command, from an index of the code and its git history. Use it first, before grep or git, for what takes more than one search or file to answer. About some code: who calls or uses it, directly or through others, what breaks if it changes, whether one thing reaches another, where a value ends up, every place of some form, how it came to be. About a change since a branch or commit: what was removed, moved or renamed, what grew, what is better or worse, how risky it is, what breaks, tests to run, forgotten files, lost error handling, new or removed copies and imports. About the whole project: size, languages, libraries, layers, circular imports, dead, copied or complex code, resource leaks, missed cancellation, risky files, commits that caused bugs, ownership. Not needed to read a file you know, to find an exact text or to look at one commit. For Rust, TypeScript, JavaScript, Python and Go.
---

# Aperture

`aperture` is an installed program. Loading this page has not run it: run it yourself, in the project, and answer from what it prints. If it says that there is no index, run `aperture index` once, in the background or with a long timeout because it can take minutes, and again if it was stopped. Later commands update the index. Add `-f text`, because the default is long JSON. Use only commands, options and properties that you see here or in `--help`, and write an `ask` query only if nothing else below fits.

## About some code

NAME is `load`, `Cart.total` or `src/cart.ts#load`.

| Question | Command |
|---|---|
| Who calls it; what does it call | `aperture callers NAME`; `aperture callees NAME`; with `-d 3` as a tree of up to 3 steps |
| Everything that reaches it, however many steps away, as a list | `aperture ask 'find functions f where f calls+ "NAME"'` |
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
| Every place with code of this form | `aperture pattern 'publish($$$)'` |
| How did it get this way; who wrote each line | `aperture history NAME`; `aperture blame FILE` |

## About a change

REV is the branch, tag or commit you were asked to compare with: for "since `v2`" it is `v2`. If you were given none, take `main`.

| Question | Command |
|---|---|
| Everything about the change | `aperture review REV` |
| What was `added`, `removed`, `moved` or `renamed`, or got another `signature` | `aperture diff REV --only moved,renamed`; `-p DIR` narrows it, and what moved out of DIR counts as `removed`. A moved file is one row; `-k function` lists every function, those in moved files too |
| Better or worse than before, in numbers | `aperture review REV --only measures` |
| How risky it is | `aperture review REV --only change-risk` |
| What breaks for users of the package | `aperture review REV --only api-changes` |
| Which tests to run | `aperture review REV --only affected-tests` |
| Changed code without tests | `aperture review REV --only untested-changes` |
| What else it affects | `aperture review REV --only change-reach` |
| Functions that got harder or easier to read; `moved` means their complexity only went into new helpers | `aperture review REV --only complexity-changed` |
| Copies it added, whole functions or parts; copies it removed | `aperture review REV --only new-copies`; `… --only copies-removed` |
| Code that lost its last use, and what only that code uses; code that only tests use now; new code that nothing uses | `aperture review REV --only lost-uses` |
| Imports that came or went | `aperture review REV --only imports-changed` |
| Files that pull in much more code now | `aperture review REV --only reach-grew` |
| Error handling or `await` that got lost | `aperture review REV --only lost-behaviour` |
| Files that were forgotten | `aperture review REV --only left-out` |

`review` and `diff` take `--only`, `analyze` does not.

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
| Functions that are hard to follow | `complexity`; `complexity metric=folded` counts single-use helpers as part of their caller |
| Copied functions; copied parts of functions | `clones`; `copied-passages` |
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

`aperture ask 'QUERY'` finds things by their properties, or a way from one thing to another:

| To find | QUERY |
|---|---|
| Long exported functions, longest first | `find functions f where f.exported and f.lines > 100 sort by f.lines show f, f.lines` |
| What in a directory reaches `query`, untested | `find functions f where f in "src/api" and f calls+ "query" and not tests calls+ f` |
| What has many callers | `find functions f where count(functions g where g calls f) >= 10` |
| Types of an interface that nothing uses | `find types t where t implements "Store" and nothing uses t` |
| What nothing in another file uses, neither in functions nor outside them | `find functions f where not (anything a where a.file != f.file) uses f` |
| Places in the code, by an example of it | ``find `parseInt($$$)` x where x in "src" and not x in tries`` |
| Comments that say something | `find comments c where c.text like "*HACK*"` |
| What has grown by 25 lines or more since a branch | `find functions f where f.lines >= f.lines at "main" + 25 show f, f.lines at "main", f.lines` |
| How many per group | `find commits c where c.is_fix and c.date > "90 days ago" and c touches "src/api" group by c.author sort by count show c.author, count` |
| Counts, most first: write the count again to sort by it or show it | `find files f sort by count(commits c where c touches f) show f, count(commits c where c touches f)` |
| Files that often change together | `find files f, files g where f cochanges g and f.path < g.path` |
| Count distinct partners | `derive partners = count find files f, files g where f cochanges g; find files f where f.partners > 3 show f.path, f.partners` |
| Pairs | `find files a, b where a imports b and b imports a and a.path < b.path` |
| Where a value ends up, unless it goes through something | ``find data path from `process.argv` to `run($$$)` avoiding `clean($$$)` show path`` |
| The same, only in new functions: name the end of the path | ``find data path from `process.argv` to `run($$$)` x where x.function added since "main"`` |
| What calls into code of a form | ``find functions f where f calls+ (functions g where `run($$$)` in g)`` |
| What can run without something before it | ``find `publish($$$)` x where execution path from entry to x avoiding `review($$$)` `` |
| What can run after something, before something else or the end (`exit`) | ``find `begin($$$)` x where execution path from x to `fail($$$)` avoiding `rollback($$$)` show x`` |

- `aperture analyze predicates` lists producer schemas. Inspect `aperture analyze predicates history.co_change` for scope, counts and evidence. Negative results refer to the scope the producer declares. `ask --explain` shows producer reuse, owner recomputation and shard I/O for eligible derived queries. Only opt trusted plugins into `predicate_cache` when all inputs are declared; bump its version when the implementation changes. Use `revision: true` with `predicate_revision` for reproducible external snapshots. `owners visited` and `closure nodes` report refresh work.
- Kinds: `functions`, `types`, `files`, `directories`, `symbols`, `anything`, `comments`, `tests`, `parameters`, `calls`, `loops`, `tries`, `branches`, `commits`, `people`.
- Verbs: `calls`, `uses`, `imports` (files and directories), `implements` (types), `touches` (commits and people). They have no dot. `+` means through any number of steps. "None" is `nothing calls f`, or `not` before the whole condition: `not x in tries`.
- Order: `find`, `where`, `group by`, `sort by` (greatest first), `limit`, `show`. At the end, `new since "main"` keeps only results that were not there then, and `gone since "main"` gives those that no longer are.
- A kind with a condition is a set, in ( ), and can stand wherever a name can: `x in (functions f where …)`, `(functions g where …) calls f`. There is no `exists` or `any`.
- Names, paths, dates and branches go in double quotes, code in backticks, the whole query in single quotes. In code, `$$$` is any arguments and `$X` any one part.
- `f in "src"` takes all below `src`, `f.directory = "src"` only what is directly in it. Leave out tests with `not f.is_test`, which files have too, and not by their path.
- Text is compared with `=` or `like "*part*"`. Mixing `and` with `or` needs parentheses.
- `show` all that is asked for: who, when, which file. If the question is whether something holds for each, `show` a `count(…)` of it: as a condition it would leave the others out.

**If your question is unlike all of these**, read `aperture ask` alone first: it prints the whole language with every property. `aperture ask "data paths"` explains one part. If a query is refused, correct it by what the message says, and do not send the same one again.

## The answer

- `possibly`, `guessed`, `heuristic` and a `?` in a path mean it is not certain. Read that code before you tell it as a fact, or say that it is unconfirmed.
- If you were asked how or why, read the code at the places it lists before you answer.
- `next:` is the command that goes one step further.
- A cut-off list says how many are missing: add `-n 500`, or `limit 500` in a query.
