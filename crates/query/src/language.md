# The query language on one page

Say what to find, give it a name, and speak of it by that name.

    find functions f
    where f in "src" and f.exported and nothing calls f

A producer can supply properties and verbs. `aperture analyze predicates` lists them.
Use `derive` before `find` to define a boolean property (one variable), a verb
(two), or a distinct target count. End each definition with a semicolon.
`ask --explain` reports reuse for incremental definitions.

    derive partners = count find files f, files g where f cochanges g;
    find files f where f.partners > 3 show f.path, f.partners

Bind a producer row to inspect fields and evidence. `as` goes on a direct
verb in a positive outer condition. You can also query its rows directly.

    find files f, files g where f cochanges g as c and c.likely_share > 0.8
    show f.path, g.path, c.together, c.evidence

    find reexports r where r.occurrences increased since "HEAD"
    show r.exporter.path, previous(r.occurrences), r.occurrences

Use `yield` to select keys and fields from a join. Entity columns form the
key. A `source` and `target` also give a verb. `provenance` explains a row.

    derive strongpairs = find files f, files g where f cochanges g as c
      yield { source: f, target: g, frequency: c.together };
    find strongpairs p where p.frequency > 10 show p.source.path, p.provenance

**Clauses**, in this order, on one line or several. Only `find` is needed.

<!--define-->    define NAME = SET                      any number; may refer to itself
<!--pair-->    find KIND f, KIND g, ...               also `functions f, g`: rows of two
    where CONDITION
<!--group-->    group by f.PROPERTY, ... [having CONDITION on count, sum(f.P), max(f.P)]
<!--count-->    sort by f.PROPERTY or count(...)       greatest first; for the least first, add `asc`
    limit N
<!--group-->    show f.PROPERTY, count(...), ...       in a group: count, count(f), sum(f.P), max(f.P)
<!--since-->    at REV                                 ask an old version
<!--since-->    new since REV | gone since REV         only results that REV did not have | that are no longer there

<!--verb-->**Verbs** say what one thing does to another, without a dot: `f calls g`. There is one for each relation, so turn the words round to ask from the other side.

<!--verb-->    f calls "save"         what calls it           "save" calls f         what it calls
<!--verb-->    f calls+ "save"        through any number of steps, at least one; `+` works after `uses`, `imports` and `implements` too
<!--verb-->    nothing calls f        f calls nothing         anything calls f

**A CONDITION is**
<!--condition-->- a verb between two things: `f calls g`, `nothing calls f`
<!--in-->- `f in "src/api"` (a path), `f in g` (stands within it: a function in a file or type, code in a function, a file in a directory), `f in SET` (is one of these)
<!--property-->- `f.lines > 100`, with `= != < <= > >=`, a number, "text", or another property such as `g.lines`, also with `+ 25` or `- 25` after it; `f.name like "get*"`, `c.text like "*TODO*"` (`*` is any text, so `"*.ts"` is what ends so; capitals matter). One of several: `(f.name = "a" or f.name = "b")`; there are no lists
<!--property-->- `f.exported`: a yes/no property alone
<!--count-->- `count(SET) >= 10`, and for "there is none" `count(SET) = 0`; a count that depends on `f` names it: `count(functions g where g calls f)`
<!--since-->- `f changed since REV`, `f added since REV`, `f.signature changed since REV`, `f.complexity at REV < 5`, and what moved: `f.path != f.path at REV`
<!--pair-->- `f != g`: another thing, even if it has the same name
<!--condition-->- a PATH: there is one, as in `where data path from `form.data` to f`
<!--condition-->- `not CONDITION`, and several joined by `and` or `or`; mixing the two needs ( )

**A SET is**
<!--set-->- a kind: `functions`
<!--set,name-->- a name or path in quotes: "chargeCard", "Cart.total", "load*", "src/db/client.ts#load" (that of this file), "src/db/client.ts", "src/db", "src/**/*.ts"
<!--set-->- some of a kind: `(functions g where g.lines > 50)`. In ( ) the names from outside still hold
<!--set,code-->- code in backticks: `publish($$$)`. `$X` is any one part, `$_` one you do not name, `$$$` any number of parts. It finds places in the code. After `find`, such a place gets a name behind the code; in a condition, code has none. If the code has a name, `$X` is the same code wherever the query says `$X` again. `$X of CODE` is that part: $H of `on($_, $H)`
- `SET or SET`
<!--call-->- a PATH, after `find` alone: `find call path from "a" to "b"` gives what it ends at, and shows a shortest way there, step by step
- a NAME that you gave

<!--call,data,execution-->**A PATH is** one of these three, each with `[avoiding SET]` at its end:
<!--call-->- `call path from SET to SET`: from function to function
<!--data-->- `data path from SET to SET`: where a value ends up. It starts at code, a parameter or a function (what this gives back) and ends at code (a call: any of its arguments), a part of it (`$SQL of `run($SQL, $$$)``) or a function (its parameters). It goes through variables, objects, calls and files. From `form.data` includes all that is read from it, such as `form.data.id`.
<!--execution-->- `execution path from SET to SET`: what can run afterwards, inside one function. Here `entry` and `exit` are the beginning and the end of that function: `execution path from x to exit`.

<!--since-->REV is a branch, tag, commit or date in quotes: `f changed since "main"`, `since "90 days ago"`. Dates are text too: `c.date > "2026-01-31"`. Whatever is not a word of the language stands in quotes.

## Good to know

- Methods are functions: `f.name` is `save`, `f.qname` is `Cart.save`. `f.kind` is `function`, `method`, `constructor`, `class`, `interface`… `f.language` is `typescript`, `python`…
- `anything g` is any function, type, other symbol, or file. Code outside functions belongs to its file, so files call and use things too: `count(anything g where g calls f)` counts such callers, `count(functions g where g calls f)` misses them. So "called only by tests" is `tests calls f and not (anything g where not g.is_test) calls f`. `files g where g calls f` counts all code in each file.
- Members: `symbols s where s in "Cart"`. Anything `x` stands in `x.function` and `x.file`, and you can go on from there: `x.function.complexity > 20`, `not x.file.is_test`, `x.file changed since "main"`, `show x.function.owner`.
- `calls+` leads into files, types and directories as a whole: `f calls+ "src/db"`.
- People and commits: `c touches f` for either; `f.owner` is who changed it most, `c.author` who made a commit, `f.changes` how many commits touched it.
- `f.exported`: other files can use it. `f.public`: other projects can, through what the package offers. `f.coverage`: percent of its lines that ran in tests. What is not known, such as the coverage of a file no report names, is neither true nor false, and its rows are marked `possibly`.
<!--since-->- `changed` includes what was added. Neither an import nor a re-export is a use; `reexported` tells the latter.
<!--property-->- `f.signature` is the text of the declaration, with types and words such as `async`: `f.signature like "*Result<*"`.
<!--group-->- `f.body` is a function's code without comments and layout, for comparing: `group by f.name, f.body having count >= 3`.
- Commits are those of all branches that led here. They are shown with author and date unless `show` says otherwise. A merge (`is_merge`) touches nothing itself. A file keeps its history when it is renamed, and so does a function that is renamed or moved as it is.
- `is_test` goes by the usual names (`.test.`, `_test`, a directory `tests`…) and what `[tests]` in `aperture.toml` adds. `generated` is code that a tool wrote; reports leave it out, and a rule can say `not f.generated`.
<!--in-->- `f.directory` is the one that directly holds the file; `f in "src"` also takes all below it.
<!--in-->- `x in tries` means in the part that is guarded, not in `catch`.

<!--data-->- A step with `?` in a path is a guess: `x.trim()` may hold what `x` held, `list.push(x)` may put it in `list`. Data is not followed through databases, files or the network.
<!--execution-->- To say "never checked first", avoid the check: `execution path from entry to x avoiding `validate($$$)``. An error that is thrown leads to `catch`, not to `exit`.

## Words

{WORDS}

## Examples

Long functions named like `load*`:

    find functions f
    where f.name like "load*" and f.lines > 100

Exported functions that no test reaches, the most complex first:

    find functions f
    where f.exported and not tests calls+ f
    sort by f.complexity
    show f, f.complexity

Calls of `eval`, counted by language:

    find `eval($$$)` x
    group by x.language having count > 3

Exported functions, and how many functions outside their directory call each:

    find functions f
    where f.exported
    sort by count(functions g where g calls f and g.directory != f.directory)
    show f, count(functions g where g calls f and g.directory != f.directory)

Settings of the environment that get into a log without being masked:

    find data path from `process.env` to `log($$$)` avoiding `mask($$$)`

Work that is begun and can fail without being rolled back:

    find `begin($$$)` x
    where execution path from x to `fail($$$)` avoiding `rollback($$$)`

Pairs of types with the same name:

    find types a, b
    where a.name = b.name and a.path < b.path

An answer marked `possibly` rests on something that could not be told for certain, such as which function a name means. A data path is `likely` if it needs no guess but something on the way can prevent it (`?` behind the step), and `possibly` if it needs one (`??`): what unknown code does, which function a name means, which item is read. The surest come first. And `2 to 5` is a count that is certainly 2 and possibly 5. Over several steps, as in `calls+`, calls that only a name connects are left out, and a note counts what they would add.
