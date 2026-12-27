Written by `cargo run --release -p aperture-conformance`; do not edit. `✓` all right, `~` something missing or only guessed, `✗` something wrong that is said to be certain.

| Feature | TypeScript | Go | Rust | Python | Git |
|---|---|---|---|---|---|
| `modules.named`: names and modules imported by name | ✓ 11/11 | ✓ 14/14 | ✓ 41/41 | ~ 11/12 | – |
| `modules.default`: default exports | ✓ 53/53 | – | – | – | – |
| `modules.namespace`: a whole module under a name | ~ 18/19 | – | – | ✓ 5/5 | – |
| `modules.rename`: imported or exported under another name | ✓ 19/19 | ✓ 7/7 | ✓ 10/10 | ✓ 8/8 | – |
| `modules.glob`: everything of a module at once | – | ✓ 6/6 | ~ 127/135 | ✗ 12/13, 1 wrong | – |
| `modules.reexport`: passed on by another module, by name | ✓ 37/37 | – | ~ 44/45 | ✓ 14/14 | – |
| `modules.reexport_all`: everything passed on, in chains | ~ 65/66 | – | ~ 44/48 | ✓ 6/6 | – |
| `modules.relative`: relative to the module (super, dots) | – | – | ~ 11/12 | ✓ 16/16 | – |
| `modules.block`: imported inside a function | – | – | ~ 23/26 | ✓ 6/6 | – |
| `modules.side_effect`: imported only to run it | ✓ 5/5 | ✓ 5/5 | – | ✓ 3/3 | – |
| `modules.dynamic`: imported while running | ~ 27/28 | – | – | ~ 7/8 | – |
| `modules.commonjs`: require and module.exports | ✗ 50/54, 2 wrong | – | – | – | – |
| `modules.type_only`: imported for types only | ~ 28/29 | – | – | ✓ 12/12 | – |
| `modules.extension`: which file a path without or with another extension is | ✓ 30/30 | – | – | – | – |
| `modules.index`: a folder as a module | ✓ 23/23 | – | ✓ 30/30 | – | – |
| `modules.package_init`: packages and __init__.py | – | – | – | ✗ 13/14, 1 wrong | – |
| `modules.package_files`: files that make one package | – | ✓ 5/5 | – | – | – |
| `modules.package_name`: packages not named like their folder | – | ✓ 14/14 | – | – | – |
| `modules.cycle`: modules that import each other | ✓ 37/37 | – | ✓ 22/22 | ~ 15/17 | – |
| `modules.alias`: paths and baseUrl of tsconfig | ✓ 58/58 | – | – | – | – |
| `modules.workspace`: packages of one repository | ✓ 28/28 | ✓ 14/14 | ✓ 18/18 | – | – |
| `modules.package_exports`: exports of package.json | ✓ 37/37 | – | – | – | – |
| `modules.package_imports`: imports of package.json | ✓ 14/14 | – | – | – | – |
| `modules.conditional`: build tags, cfg, try and if | – | ✓ 16/16 | ~ 59/68 | ~ 11/13 | – |
| `modules.test_files`: tests that use what they test | – | ~ 19/20 | ✓ 11/11 | ✓ 5/5 | – |
| `modules.external`: what is not in the project is not mistaken for it | ~ 12/14 | ✓ 17/17 | ~ 36/38 | ✓ 19/19 | – |
| `modules.same_name`: one name in several modules | ✓ 14/14 | ✓ 19/19 | ✓ 23/23 | ✓ 12/12 | – |
| `names.shadowing`: an inner name hides an outer one | ✓ 65/65 | ✗ 59/61, 2 wrong | ✗ 77/79, 2 wrong | ✓ 50/50 | – |
| `names.hoisting`: used before it is defined | ✗ 8/10, 2 wrong | ✓ 10/10 | ✓ 5/5 | ✓ 4/4 | – |
| `names.nested`: functions in functions, closures | ✓ 19/19 | ✓ 9/9 | ✓ 18/18 | ✓ 17/17 | – |
| `names.spaces`: a type and a value of one name | ~ 13/14 | – | ✗ 11/15, 4 wrong | – | – |
| `names.namespace`: namespaces | ✓ 15/15 | – | – | – | – |
| `names.merged`: declarations that are merged | ~ 21/22 | – | – | – | – |
| `names.same`: defined again | – | – | – | ✓ 3/3 | – |
| `names.global`: globals | ~ 6/8 | – | – | ✓ 8/8 | – |
| `names.unrelated`: same name, but something else | ✓ 22/22 | ~ 26/27 | ✗ 57/60, 2 wrong | ~ 22/24 | – |
| `members.method`: methods | ✓ 31/31 | ✓ 64/64 | ~ 40/41 | ✓ 48/48 | – |
| `members.field`: fields, read, written and called through | ✓ 23/23 | ✓ 34/34 | ✓ 60/60 | ~ 28/33 | – |
| `members.static`: static members | ✓ 23/23 | – | ✓ 16/16 | ✓ 25/25 | – |
| `members.private`: private members | ✓ 7/7 | – | – | ✓ 9/9 | – |
| `members.accessor`: getters and properties | ✓ 11/11 | – | – | ✓ 18/18 | – |
| `members.constructor`: fields that a constructor sets | ✓ 29/29 | – | – | ~ 17/19 | – |
| `members.inherited`: inherited members, super, resolution order | ~ 69/71 | – | – | ✗ 61/62, 1 wrong | – |
| `members.embedded`: embedded structs and interfaces | – | ~ 125/127 | – | – | – |
| `members.computed`: member named by a string | ✓ 4/4 | – | – | ✓ 5/5 | – |
| `members.optional`: optional chaining | ✓ 24/24 | – | – | – | – |
| `members.chain`: calls on the results of calls | ✓ 24/24 | ✓ 19/19 | ✓ 15/15 | ✓ 22/22 | – |
| `members.class_expression`: classes without a name | ✓ 5/5 | – | – | – | – |
| `members.deref`: through Deref and smart pointers | – | – | ✓ 61/61 | – | – |
| `members.operator`: operators and special methods | – | – | ~ 50/52 | ~ 28/31 | – |
| `data.object_literal`: fields of literals, tables of functions | ~ 49/51 | ~ 37/40 | ~ 20/22 | ✓ 5/5 | – |
| `data.enum`: enums and constants | ~ 35/36 | ✓ 15/15 | ~ 61/63 | ✓ 14/14 | – |
| `data.destructuring`: fields taken by patterns | ~ 55/58 | – | ~ 25/28 | – | – |
| `data.record`: dataclasses, named tuples, slots | – | – | – | ~ 47/49 | – |
| `types.inferred`: the type of a result | ~ 61/62 | ✓ 96/96 | ~ 64/66 | ✓ 32/32 | – |
| `types.collections`: elements of lists, maps, tuples, channels | ~ 73/74 | ~ 91/94 | ✓ 82/82 | ~ 65/72 | – |
| `types.option`: optional values and results | – | – | ✓ 57/57 | ✓ 19/19 | – |
| `types.promise`: awaited values | ~ 48/51 | – | ✓ 15/15 | ✓ 16/16 | – |
| `types.generic`: generics | ~ 61/64 | ~ 118/119 | ~ 84/85 | ~ 46/50 | – |
| `types.alias`: type aliases | ✓ 35/35 | ✓ 40/40 | ✓ 23/23 | ~ 14/15 | – |
| `types.composed`: unions and intersections | ✓ 28/28 | – | – | – | – |
| `types.narrowing`: types known after a check | ✗ 63/67, 3 wrong | ✓ 35/35 | – | ~ 24/26 | – |
| `types.extends`: interfaces made of others | ✓ 15/15 | ✓ 15/15 | – | – | – |
| `types.computed`: types made from types | ~ 64/65 | – | ✓ 63/63 | – | – |
| `types.iteration`: iterators and generators | ~ 9/10 | ~ 17/18 | ~ 32/33 | ~ 7/10 | – |
| `types.recursive`: types that hold themselves | ✓ 14/14 | ✓ 14/14 | ✓ 29/29 | – | – |
| `dispatch.interface`: what implements an interface or trait | ✓ 43/43 | ~ 93/95 | ~ 112/115 | ✓ 18/18 | – |
| `dispatch.abstract`: abstract methods | ✓ 10/10 | – | – | ✓ 25/25 | – |
| `dispatch.override`: methods that replace others | ✓ 19/19 | – | ✓ 40/40 | ✓ 15/15 | – |
| `dispatch.structural`: fits without saying so | ✓ 29/29 | – | – | ~ 13/14 | – |
| `dispatch.outside`: interfaces of others | – | ✓ 13/13 | ✓ 16/16 | – | – |
| `functions.value`: functions passed, stored and returned | ✓ 56/56 | ✓ 56/56 | ✓ 61/61 | ✓ 35/35 | – |
| `functions.arrow`: arrows, lambdas, function expressions | ~ 14/16 | – | – | ✓ 5/5 | – |
| `functions.overload`: overloads | ✓ 12/12 | – | – | – | – |
| `functions.default`: default and variadic parameters | ✓ 7/7 | ✓ 9/9 | – | ✓ 6/6 | – |
| `functions.generator`: generators that call others | ✓ 5/5 | – | – | – | – |
| `functions.tagged`: tagged templates | ✓ 5/5 | – | – | – | – |
| `functions.attached`: functions put on an object later | ~ 12/13 | – | – | ~ 6/7 | – |
| `functions.async`: async calls, go and defer | ✓ 6/6 | ✓ 7/7 | – | – | – |
| `functions.recursive`: functions that call themselves | ✓ 7/7 | ✓ 7/7 | ✓ 9/9 | ✓ 7/7 | – |
| `functions.constructor`: constructors | ✓ 15/15 | – | – | ✓ 6/6 | – |
| `syntax.text`: names in comments and strings are not uses | ✓ 13/13 | ✓ 4/4 | ✓ 10/10 | ✓ 11/11 | – |
| `syntax.unicode`: names and texts beyond ASCII | ✓ 8/8 | ✓ 11/11 | ✗ 11/14, 1 wrong | ✓ 7/7 | – |
| `syntax.layout`: calls over several lines | ✓ 3/3 | – | – | ✓ 6/6 | – |
| `syntax.decorator`: decorators and attributes | ✓ 18/18 | – | ✓ 4/4 | ✓ 26/26 | – |
| `syntax.jsx`: JSX | ~ 63/67 | – | – | – | – |
| `syntax.macro`: macros | – | – | ~ 57/60 | – | – |
| `syntax.broken`: files with syntax errors | ~ 54/61 | ~ 66/70 | ~ 64/71 | ~ 42/48 | – |
| `defs.kinds`: every kind of definition | ✓ 22/22 | ✓ 24/24 | ✓ 38/38 | ~ 27/29 | – |
| `defs.variables`: several variables at once | ~ 13/18 | ✓ 19/19 | – | – | – |
| `defs.exports`: what others can use | ✓ 15/15 | ✓ 8/8 | ✓ 13/13 | – | – |
| `history.created`: the commit that adds a function | – | – | – | – | ✓ 8/8 |
| `history.changed`: commits that change it | – | – | – | – | ~ 24/28 |
| `history.unchanged`: commits that only change what is around it | – | – | – | – | ✓ 11/11 |
| `history.file_renamed`: through renames of files | – | – | – | – | ~ 23/24 |
| `history.deleted`: deleted and restored | – | – | – | – | ✗ 7/9, 2 wrong |
| `history.merge`: branches and merges | – | – | – | – | ~ 13/15 |
| `history.languages`: methods of each language | – | – | – | – | ✓ 22/22 |
| `history.blame`: whose lines they are | – | – | – | – | ✓ 4/4 |
