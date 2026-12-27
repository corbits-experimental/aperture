Written by `cargo run --release -p aperture-conformance`; do not edit. `✓` all right, `~` something missing or only guessed, `✗` something wrong that is said to be certain.

| Feature | TypeScript | Go | Rust | Python | Git |
|---|---|---|---|---|---|
| `modules.named`: names and modules imported by name | ✓ 14/14 | ✓ 22/22 | ✓ 61/61 | ✓ 18/18 | – |
| `modules.default`: default exports | ✓ 65/65 | – | – | – | – |
| `modules.namespace`: a whole module under a name | ✓ 24/24 | – | – | ✓ 7/7 | – |
| `modules.rename`: imported or exported under another name | ✓ 24/24 | ✓ 11/11 | ✓ 15/15 | ✓ 12/12 | – |
| `modules.glob`: everything of a module at once | – | ✓ 10/10 | ✓ 176/176 | ✓ 21/21 | – |
| `modules.reexport`: passed on by another module, by name | ✓ 43/43 | – | ✓ 62/62 | ✓ 19/19 | – |
| `modules.reexport_all`: everything passed on, in chains | ✓ 78/78 | – | ✓ 59/59 | ✓ 8/8 | – |
| `modules.relative`: relative to the module (super, dots) | – | – | ✓ 18/18 | ✓ 22/22 | – |
| `modules.block`: imported inside a function | – | – | ✗ 33/35, 2 wrong | ✓ 10/10 | – |
| `modules.side_effect`: imported only to run it | ✓ 5/5 | ✓ 7/7 | – | ✓ 3/3 | – |
| `modules.dynamic`: imported while running | ✓ 101/101 | – | – | ✓ 12/12 | – |
| `modules.commonjs`: require and module.exports | ✗ 60/63, 2 wrong | – | – | – | – |
| `modules.type_only`: imported for types only | ✓ 32/32 | – | – | ✓ 15/15 | – |
| `modules.extension`: which file a path without or with another extension is | ✓ 38/38 | – | – | – | – |
| `modules.index`: a folder as a module | ✓ 30/30 | – | ✓ 45/45 | – | – |
| `modules.package_init`: packages and __init__.py | – | – | – | ✓ 27/27 | – |
| `modules.package_files`: files that make one package | – | ✓ 9/9 | – | – | – |
| `modules.package_name`: packages not named like their folder | – | ✓ 41/41 | – | – | – |
| `modules.cycle`: modules that import each other | ✓ 188/188 | – | ✓ 110/110 | ✓ 94/94 | – |
| `modules.alias`: paths and baseUrl of tsconfig | ✓ 75/75 | – | – | – | – |
| `modules.workspace`: packages of one repository | ✓ 39/39 | ✓ 22/22 | ✓ 32/32 | – | – |
| `modules.package_exports`: exports of package.json | ✓ 54/54 | – | – | – | – |
| `modules.package_imports`: imports of package.json | ✓ 18/18 | – | – | – | – |
| `modules.conditional`: build tags, cfg, try and if | – | ✓ 30/30 | ~ 84/92 | ~ 16/18 | – |
| `modules.test_files`: tests that use what they test | – | ✓ 28/28 | ✓ 19/19 | ✓ 7/7 | – |
| `modules.external`: what is not in the project is not mistaken for it | ✓ 18/18 | ✓ 24/24 | ✓ 52/52 | ✓ 23/23 | – |
| `modules.same_name`: one name in several modules | ✓ 20/20 | ✓ 32/32 | ✓ 35/35 | ✓ 19/19 | – |
| `names.shadowing`: an inner name hides an outer one | ✓ 83/83 | ✓ 94/94 | ✓ 117/117 | ✓ 80/80 | – |
| `names.hoisting`: used before it is defined | ✓ 14/14 | ✓ 19/19 | ✓ 10/10 | ✓ 8/8 | – |
| `names.nested`: functions in functions, closures | ✓ 28/28 | ✓ 14/14 | ✓ 27/27 | ✓ 28/28 | – |
| `names.spaces`: a type and a value of one name | ✓ 16/16 | – | ✓ 22/22 | – | – |
| `names.namespace`: namespaces | ✓ 17/17 | – | – | – | – |
| `names.merged`: declarations that are merged | ✓ 25/25 | – | – | – | – |
| `names.same`: defined again | – | – | – | ✓ 6/6 | – |
| `names.global`: globals | ~ 13/14 | – | – | ✓ 11/11 | – |
| `names.unrelated`: same name, but something else | ✓ 26/26 | ~ 39/40 | ✓ 80/80 | ✓ 34/34 | – |
| `members.method`: methods | ✓ 39/39 | ✓ 97/97 | ✓ 66/66 | ✓ 71/71 | – |
| `members.field`: fields, read, written and called through | ✓ 28/28 | ✓ 47/47 | ✓ 88/88 | ✓ 85/85 | – |
| `members.static`: static members | ✓ 30/30 | – | ✓ 25/25 | ✓ 33/33 | – |
| `members.private`: private members | ✓ 8/8 | – | – | ✓ 13/13 | – |
| `members.accessor`: getters and properties | ✓ 13/13 | – | – | ✓ 25/25 | – |
| `members.constructor`: fields that a constructor sets | ✓ 31/31 | – | – | ✓ 26/26 | – |
| `members.inherited`: inherited members, super, resolution order | ~ 87/89 | – | – | ✓ 90/90 | – |
| `members.embedded`: embedded structs and interfaces | – | ✓ 184/184 | – | – | – |
| `members.computed`: member named by a string | ✓ 5/5 | – | – | ✓ 7/7 | – |
| `members.optional`: optional chaining | ✓ 29/29 | – | – | – | – |
| `members.chain`: calls on the results of calls | ✓ 34/34 | ✓ 31/31 | ✓ 26/26 | ✓ 31/31 | – |
| `members.class_expression`: classes without a name | ✓ 7/7 | – | – | – | – |
| `members.deref`: through Deref and smart pointers | – | – | ✓ 80/80 | – | – |
| `members.operator`: operators and special methods | – | – | ✓ 70/70 | ✓ 43/43 | – |
| `data.object_literal`: fields of literals, tables of functions | ✓ 60/60 | ~ 59/60 | ✓ 27/27 | ✓ 7/7 | – |
| `data.enum`: enums and constants | ✓ 39/39 | ✓ 20/20 | ✓ 88/88 | ✓ 15/15 | – |
| `data.destructuring`: fields taken by patterns | ✓ 66/66 | – | ✓ 37/37 | – | – |
| `data.record`: dataclasses, named tuples, slots | – | – | – | ✓ 62/62 | – |
| `types.inferred`: the type of a result | ✓ 78/78 | ✓ 142/142 | ✓ 99/99 | ✓ 51/51 | – |
| `types.collections`: elements of lists, maps, tuples, channels | ✓ 98/98 | ✓ 130/130 | ✓ 118/118 | ✓ 116/116 | – |
| `types.option`: optional values and results | – | – | ✓ 82/82 | ✓ 26/26 | – |
| `types.promise`: awaited values | ✓ 94/94 | – | ✓ 26/26 | ✓ 25/25 | – |
| `types.generic`: generics | ✓ 95/95 | ✓ 166/166 | ✓ 129/129 | ✓ 66/66 | – |
| `types.alias`: type aliases | ✓ 41/41 | ✓ 59/59 | ✓ 34/34 | ✓ 23/23 | – |
| `types.composed`: unions and intersections | ✓ 33/33 | – | – | – | – |
| `types.narrowing`: types known after a check | ✓ 140/140 | ✓ 50/50 | – | ✓ 37/37 | – |
| `types.extends`: interfaces made of others | ✓ 18/18 | ✓ 22/22 | – | – | – |
| `types.computed`: types made from types | ✓ 73/73 | – | ✓ 94/94 | – | – |
| `types.iteration`: iterators and generators | ✓ 14/14 | ✓ 26/26 | ✓ 52/52 | ✓ 35/35 | – |
| `types.recursive`: types that hold themselves | ✓ 15/15 | ✓ 18/18 | ✓ 38/38 | – | – |
| `dispatch.interface`: what implements an interface or trait | ✓ 48/48 | ✓ 141/141 | ✓ 168/168 | ✓ 24/24 | – |
| `dispatch.abstract`: abstract methods | ✓ 11/11 | – | – | ✓ 33/33 | – |
| `dispatch.override`: methods that replace others | ✓ 21/21 | – | ✓ 62/62 | ✓ 21/21 | – |
| `dispatch.structural`: fits without saying so | ✓ 35/35 | – | – | ~ 21/22 | – |
| `dispatch.outside`: interfaces of others | – | ✓ 18/18 | ✓ 21/21 | – | – |
| `functions.value`: functions passed, stored and returned | ✓ 71/71 | ✓ 82/82 | ✓ 84/84 | ✓ 49/49 | – |
| `functions.arrow`: arrows, lambdas, function expressions | ✓ 22/22 | – | – | ✓ 9/9 | – |
| `functions.overload`: overloads | ✓ 17/17 | – | – | – | – |
| `functions.default`: default and variadic parameters | ✓ 10/10 | ✓ 14/14 | – | ✓ 10/10 | – |
| `functions.generator`: generators that call others | ✓ 8/8 | – | – | – | – |
| `functions.tagged`: tagged templates | ✓ 7/7 | – | – | – | – |
| `functions.attached`: functions put on an object later | ✓ 18/18 | – | – | ~ 9/10 | – |
| `functions.async`: async calls, go and defer | ✓ 10/10 | ✓ 14/14 | – | – | – |
| `functions.recursive`: functions that call themselves | ✓ 9/9 | ✓ 9/9 | ✓ 12/12 | ✓ 10/10 | – |
| `functions.constructor`: constructors | ✓ 17/17 | – | – | ✓ 9/9 | – |
| `syntax.text`: names in comments and strings are not uses | ✓ 20/20 | ✓ 8/8 | ✓ 18/18 | ✓ 16/16 | – |
| `syntax.unicode`: names and texts beyond ASCII | ✓ 13/13 | ✓ 22/22 | ✓ 24/24 | ✓ 12/12 | – |
| `syntax.layout`: calls over several lines | ✓ 5/5 | – | – | ✓ 10/10 | – |
| `syntax.decorator`: decorators and attributes | ✓ 21/21 | – | ✓ 8/8 | ✓ 36/36 | – |
| `syntax.jsx`: JSX | ~ 75/76 | – | – | – | – |
| `syntax.macro`: macros | – | – | ✓ 133/133 | – | – |
| `syntax.broken`: files with syntax errors | ~ 90/91 | ~ 122/123 | ~ 124/125 | ~ 83/84 | – |
| `defs.kinds`: every kind of definition | ✓ 24/24 | ✓ 41/41 | ✓ 62/62 | ✓ 38/38 | – |
| `defs.variables`: several variables at once | ✓ 19/19 | ✓ 29/29 | – | – | – |
| `defs.exports`: what others can use | ✓ 21/21 | ✓ 16/16 | ✓ 21/21 | – | – |
| `defs.public`: what a package offers to other projects | ✓ 138/138 | ✓ 94/94 | ✓ 149/149 | ✓ 34/34 | – |
| `uses.callers`: the function that a call stands in | ✓ 65/65 | ✓ 38/38 | ✓ 44/44 | ✓ 38/38 | – |
| `uses.unused`: what nothing uses | ✓ 63/63 | ✓ 55/55 | ✓ 85/85 | ✓ 37/37 | – |
| `flow.local`: a value through variables, texts and branches | ✓ 102/102 | ✓ 47/47 | ✓ 58/58 | ✓ 97/97 | – |
| `flow.call`: through functions, closures and callbacks | ✓ 158/158 | ✓ 147/147 | ✓ 77/77 | ✓ 136/136 | – |
| `flow.files`: through functions of other files | ✓ 56/56 | ✓ 58/58 | ✓ 68/68 | ✓ 45/45 | – |
| `flow.fields`: through parts of objects, and not through other parts | ✓ 147/147 | ✓ 80/80 | ~ 189/191 | ✓ 91/91 | – |
| `flow.collections`: through lists, maps and loops | ~ 60/61 | ~ 62/63 | ~ 57/59 | ~ 51/52 | – |
| `diff.added`: functions that a commit adds and takes away | – | – | – | – | ✓ 29/29 |
| `diff.changed`: functions that it changes, by body or declaration | – | – | – | – | ✓ 28/28 |
| `diff.moved`: functions that it renames or moves | – | – | – | – | ✓ 21/21 |
| `diff.unchanged`: functions that stay the same, though what is around them does not | – | – | – | – | ✓ 22/22 |
| `history.created`: the commit that adds a function | – | – | – | – | ✓ 10/10 |
| `history.changed`: commits that change it | – | – | – | – | ~ 39/43 |
| `history.unchanged`: commits that only change what is around it | – | – | – | – | ✓ 17/17 |
| `history.file_renamed`: through renames of files | – | – | – | – | ~ 36/37 |
| `history.deleted`: deleted and restored | – | – | – | – | ✓ 15/15 |
| `history.merge`: branches and merges | – | – | – | – | ~ 21/23 |
| `history.languages`: methods of each language | – | – | – | – | ✓ 34/34 |
| `history.blame`: whose lines they are | – | – | – | – | ✓ 6/6 |
