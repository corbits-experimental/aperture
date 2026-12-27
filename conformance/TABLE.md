Written by `cargo run --release -p aperture-conformance`; do not edit. `✓` all right, `~` something missing or only guessed, `✗` something wrong that is said to be certain.

| Feature | TypeScript | Go | Rust | Python | Git |
|---|---|---|---|---|---|
| `modules.named`: names and modules imported by name | ✓ 11/11 | ✓ 14/14 | ✓ 41/41 | ✓ 12/12 | – |
| `modules.default`: default exports | ✓ 53/53 | – | – | – | – |
| `modules.namespace`: a whole module under a name | ✓ 19/19 | – | – | ✓ 5/5 | – |
| `modules.rename`: imported or exported under another name | ✓ 19/19 | ✓ 7/7 | ✓ 10/10 | ✓ 8/8 | – |
| `modules.glob`: everything of a module at once | – | ✓ 6/6 | ✓ 135/135 | ✓ 13/13 | – |
| `modules.reexport`: passed on by another module, by name | ✓ 37/37 | – | ✓ 45/45 | ✓ 14/14 | – |
| `modules.reexport_all`: everything passed on, in chains | ✓ 66/66 | – | ✓ 48/48 | ✓ 6/6 | – |
| `modules.relative`: relative to the module (super, dots) | – | – | ✓ 12/12 | ✓ 16/16 | – |
| `modules.block`: imported inside a function | – | – | ✗ 25/27, 2 wrong | ✓ 6/6 | – |
| `modules.side_effect`: imported only to run it | ✓ 5/5 | ✓ 5/5 | – | ✓ 3/3 | – |
| `modules.dynamic`: imported while running | ~ 27/28 | – | – | ✓ 9/9 | – |
| `modules.commonjs`: require and module.exports | ✗ 51/54, 2 wrong | – | – | – | – |
| `modules.type_only`: imported for types only | ✓ 29/29 | – | – | ✓ 12/12 | – |
| `modules.extension`: which file a path without or with another extension is | ✓ 30/30 | – | – | – | – |
| `modules.index`: a folder as a module | ✓ 23/23 | – | ✓ 30/30 | – | – |
| `modules.package_init`: packages and __init__.py | – | – | – | ✓ 19/19 | – |
| `modules.package_files`: files that make one package | – | ✓ 5/5 | – | – | – |
| `modules.package_name`: packages not named like their folder | – | ✓ 25/25 | – | – | – |
| `modules.cycle`: modules that import each other | ✓ 37/37 | – | ✓ 22/22 | ✓ 17/17 | – |
| `modules.alias`: paths and baseUrl of tsconfig | ✓ 58/58 | – | – | – | – |
| `modules.workspace`: packages of one repository | ✓ 28/28 | ✓ 14/14 | ✓ 18/18 | – | – |
| `modules.package_exports`: exports of package.json | ✓ 37/37 | – | – | – | – |
| `modules.package_imports`: imports of package.json | ✓ 14/14 | – | – | – | – |
| `modules.conditional`: build tags, cfg, try and if | – | ✓ 16/16 | ~ 60/68 | ~ 11/13 | – |
| `modules.test_files`: tests that use what they test | – | ✓ 20/20 | ✓ 11/11 | ✓ 5/5 | – |
| `modules.external`: what is not in the project is not mistaken for it | ✓ 14/14 | ✓ 17/17 | ✓ 38/38 | ✓ 19/19 | – |
| `modules.same_name`: one name in several modules | ✓ 14/14 | ✓ 19/19 | ✓ 23/23 | ✓ 12/12 | – |
| `names.shadowing`: an inner name hides an outer one | ✓ 65/65 | ✓ 61/61 | ✓ 79/79 | ✓ 50/50 | – |
| `names.hoisting`: used before it is defined | ✓ 10/10 | ✓ 10/10 | ✓ 5/5 | ✓ 4/4 | – |
| `names.nested`: functions in functions, closures | ✓ 19/19 | ✓ 9/9 | ✓ 18/18 | ✓ 17/17 | – |
| `names.spaces`: a type and a value of one name | ✓ 14/14 | – | ✓ 15/15 | – | – |
| `names.namespace`: namespaces | ✓ 15/15 | – | – | – | – |
| `names.merged`: declarations that are merged | ✓ 22/22 | – | – | – | – |
| `names.same`: defined again | – | – | – | ✓ 3/3 | – |
| `names.global`: globals | ~ 9/10 | – | – | ✓ 8/8 | – |
| `names.unrelated`: same name, but something else | ✓ 22/22 | ~ 26/27 | ✓ 60/60 | ✓ 25/25 | – |
| `members.method`: methods | ✓ 31/31 | ✓ 64/64 | ✓ 41/41 | ✓ 48/48 | – |
| `members.field`: fields, read, written and called through | ✓ 23/23 | ✓ 34/34 | ✓ 60/60 | ✓ 66/66 | – |
| `members.static`: static members | ✓ 23/23 | – | ✓ 16/16 | ✓ 25/25 | – |
| `members.private`: private members | ✓ 7/7 | – | – | ✓ 9/9 | – |
| `members.accessor`: getters and properties | ✓ 11/11 | – | – | ✓ 18/18 | – |
| `members.constructor`: fields that a constructor sets | ✓ 29/29 | – | – | ✓ 20/20 | – |
| `members.inherited`: inherited members, super, resolution order | ~ 69/71 | – | – | ✓ 62/62 | – |
| `members.embedded`: embedded structs and interfaces | – | ✓ 127/127 | – | – | – |
| `members.computed`: member named by a string | ✓ 4/4 | – | – | ✓ 5/5 | – |
| `members.optional`: optional chaining | ✓ 24/24 | – | – | – | – |
| `members.chain`: calls on the results of calls | ✓ 24/24 | ✓ 19/19 | ✓ 15/15 | ✓ 22/22 | – |
| `members.class_expression`: classes without a name | ✓ 5/5 | – | – | – | – |
| `members.deref`: through Deref and smart pointers | – | – | ✓ 61/61 | – | – |
| `members.operator`: operators and special methods | – | – | ✓ 52/52 | ✓ 31/31 | – |
| `data.object_literal`: fields of literals, tables of functions | ✓ 51/51 | ~ 39/40 | ✓ 22/22 | ✓ 5/5 | – |
| `data.enum`: enums and constants | ✓ 36/36 | ✓ 15/15 | ✓ 64/64 | ✓ 14/14 | – |
| `data.destructuring`: fields taken by patterns | ✓ 58/58 | – | ✓ 28/28 | – | – |
| `data.record`: dataclasses, named tuples, slots | – | – | – | ✓ 50/50 | – |
| `types.inferred`: the type of a result | ✓ 62/62 | ✓ 96/96 | ✓ 66/66 | ✓ 32/32 | – |
| `types.collections`: elements of lists, maps, tuples, channels | ✓ 83/83 | ✓ 94/94 | ✓ 82/82 | ✓ 84/84 | – |
| `types.option`: optional values and results | – | – | ✓ 57/57 | ✓ 19/19 | – |
| `types.promise`: awaited values | ✓ 72/72 | – | ✓ 15/15 | ✓ 16/16 | – |
| `types.generic`: generics | ✓ 77/77 | ✓ 119/119 | ✓ 85/85 | ✓ 51/51 | – |
| `types.alias`: type aliases | ✓ 35/35 | ✓ 40/40 | ✓ 23/23 | ✓ 15/15 | – |
| `types.composed`: unions and intersections | ✓ 28/28 | – | – | – | – |
| `types.narrowing`: types known after a check | ✓ 120/120 | ✓ 35/35 | – | ✓ 26/26 | – |
| `types.extends`: interfaces made of others | ✓ 15/15 | ✓ 15/15 | – | – | – |
| `types.computed`: types made from types | ✓ 65/65 | – | ✓ 63/63 | – | – |
| `types.iteration`: iterators and generators | ✓ 10/10 | ✓ 18/18 | ✓ 33/33 | ✓ 10/10 | – |
| `types.recursive`: types that hold themselves | ✓ 14/14 | ✓ 14/14 | ✓ 29/29 | – | – |
| `dispatch.interface`: what implements an interface or trait | ✓ 43/43 | ✓ 93/93 | ✓ 115/115 | ✓ 18/18 | – |
| `dispatch.abstract`: abstract methods | ✓ 10/10 | – | – | ✓ 25/25 | – |
| `dispatch.override`: methods that replace others | ✓ 19/19 | – | ✓ 40/40 | ✓ 15/15 | – |
| `dispatch.structural`: fits without saying so | ✓ 29/29 | – | – | ~ 13/14 | – |
| `dispatch.outside`: interfaces of others | – | ✓ 13/13 | ✓ 16/16 | – | – |
| `functions.value`: functions passed, stored and returned | ✓ 56/56 | ✓ 56/56 | ✓ 61/61 | ✓ 35/35 | – |
| `functions.arrow`: arrows, lambdas, function expressions | ✓ 16/16 | – | – | ✓ 5/5 | – |
| `functions.overload`: overloads | ✓ 12/12 | – | – | – | – |
| `functions.default`: default and variadic parameters | ✓ 7/7 | ✓ 9/9 | – | ✓ 6/6 | – |
| `functions.generator`: generators that call others | ✓ 5/5 | – | – | – | – |
| `functions.tagged`: tagged templates | ✓ 5/5 | – | – | – | – |
| `functions.attached`: functions put on an object later | ✓ 13/13 | – | – | ~ 6/7 | – |
| `functions.async`: async calls, go and defer | ✓ 6/6 | ✓ 7/7 | – | – | – |
| `functions.recursive`: functions that call themselves | ✓ 7/7 | ✓ 7/7 | ✓ 9/9 | ✓ 7/7 | – |
| `functions.constructor`: constructors | ✓ 15/15 | – | – | ✓ 6/6 | – |
| `syntax.text`: names in comments and strings are not uses | ✓ 13/13 | ✓ 4/4 | ✓ 10/10 | ✓ 11/11 | – |
| `syntax.unicode`: names and texts beyond ASCII | ✓ 8/8 | ✓ 11/11 | ✓ 13/13 | ✓ 7/7 | – |
| `syntax.layout`: calls over several lines | ✓ 3/3 | – | – | ✓ 6/6 | – |
| `syntax.decorator`: decorators and attributes | ✓ 18/18 | – | ✓ 4/4 | ✓ 26/26 | – |
| `syntax.jsx`: JSX | ~ 66/67 | – | – | – | – |
| `syntax.macro`: macros | – | – | ✓ 77/77 | – | – |
| `syntax.broken`: files with syntax errors | ~ 60/61 | ~ 69/70 | ~ 70/71 | ~ 47/48 | – |
| `defs.kinds`: every kind of definition | ✓ 22/22 | ✓ 24/24 | ✓ 38/38 | ✓ 30/30 | – |
| `defs.variables`: several variables at once | ✓ 18/18 | ✓ 19/19 | – | – | – |
| `defs.exports`: what others can use | ✓ 15/15 | ✓ 8/8 | ✓ 13/13 | – | – |
| `history.created`: the commit that adds a function | – | – | – | – | ✓ 8/8 |
| `history.changed`: commits that change it | – | – | – | – | ~ 24/28 |
| `history.unchanged`: commits that only change what is around it | – | – | – | – | ✓ 11/11 |
| `history.file_renamed`: through renames of files | – | – | – | – | ~ 23/24 |
| `history.deleted`: deleted and restored | – | – | – | – | ✓ 9/9 |
| `history.merge`: branches and merges | – | – | – | – | ~ 13/15 |
| `history.languages`: methods of each language | – | – | – | – | ✓ 22/22 |
| `history.blame`: whose lines they are | – | – | – | – | ✓ 4/4 |
