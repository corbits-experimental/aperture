mod common;

use aperture_lib::{Aperture, model::Shape};
use common::project;
use serde_json::{Value, json};

fn rows(a: &Aperture, analysis: &str, params: Value) -> Vec<Vec<Value>> {
    let report = a.analyze(analysis, params.as_object().unwrap()).unwrap();
    let Shape::Table { rows, .. } = report.shape else {
        panic!()
    };
    rows
}

fn one(a: &Aperture, name: &str) -> Vec<Value> {
    let mut facts = rows(a, "predicates", json!({"name":name}));
    assert_eq!(facts.len(), 1, "{name}: {facts:?}");
    let row = facts.pop().unwrap();
    let fields = &row[2];
    assert!(fields["end"].as_u64().unwrap() > fields["start"].as_u64().unwrap());
    assert_eq!(row[3], fields["confidence"] != "heuristic");
    assert!(!fields["view"].as_str().unwrap().is_empty());
    row
}

#[test]
fn rust_trait_edges_keep_declaration_and_use_sites_distinct() {
    let (_dir, a) = project(&[(
        "src/lib.rs",
        "pub trait Base {}\npub trait Paint: Base {}\npub trait Convert<T> {}\npub struct Wall;\nimpl Convert<u8> for Wall {}\nimpl Convert<u16> for Wall {}\n",
    )]);
    let row = one(&a, "rust.trait_impl");
    let f = &row[2];
    assert_eq!(f["type_name"], "Wall");
    assert_eq!(f["type_kind"], "struct");
    assert_eq!(f["type_line"], 4);
    assert_eq!(f["trait_name"], "Convert");
    assert_eq!(f["trait_line"], 3);
    assert_eq!(f["line"], 5);
    assert_eq!(f["path"], "src/lib.rs");
    assert_eq!(f["occurrences"], 2);
    assert_eq!(row[4].as_array().unwrap().len(), 2);
    assert!(row[4].to_string().contains("src/lib.rs:6"));
    let bound = one(&a, "rust.supertrait");
    assert_eq!(bound[2]["type_name"], "Paint");
    assert_eq!(bound[2]["trait_name"], "Base");
    assert_eq!(
        json!(rows(
            &a,
            "ask",
            json!({"query":"find types a, types b where a has_supertrait b show a.name, b.name"})
        )),
        json!([["Paint", "Base"]])
    );
}

#[test]
fn reexports_merge_names_and_retain_each_span() {
    let (_dir, a) = project(&[
        ("api.js", "export const x = 1, y = 2;\n"),
        (
            "index.js",
            "export {y as renamed} from './api'; export {x} from './api';\nexport * from './api';\nexport * from 'external';\n",
        ),
    ]);
    let row = one(&a, "typescript.reexport");
    assert_eq!(row[0], json!(["index.js", "api.js"]));
    let f = &row[2];
    assert_eq!(f["language"], "javascript");
    assert_eq!(f["mechanism"], "re-export");
    assert_eq!(f["names"], "*,x,y");
    assert_eq!(f["wildcard"], true);
    assert_eq!(f["line"], 1);
    assert_eq!(f["start"], 0);
    assert_eq!(f["confidence"], "scoped");
    assert_eq!(f["occurrences"], 3);
    assert_eq!(row[4].as_array().unwrap().len(), 3);
    assert!(row[4].to_string().contains("re-export:y -> api.js"));
}

#[test]
fn type_only_imports_exclude_mixed_declarations() {
    let (_dir, a) = project(&[
        (
            "api.ts",
            "export interface A {}\nexport interface B {}\nexport const x = 1;\n",
        ),
        (
            "types.ts",
            "import type {A as Alias} from './api';\nimport {type B} from './api';\n",
        ),
        ("mixed.ts", "import {type A, x} from './api';\n"),
    ]);
    let row = one(&a, "typescript.type_import");
    assert_eq!(row[0], json!(["types.ts", "api.ts"]));
    assert_eq!(row[2]["names"], "A,B");
    assert_eq!(row[2]["occurrences"], 2);
    assert_eq!(row[2]["wildcard"], false);
    assert_eq!(
        json!(rows(
            &a,
            "ask",
            json!({"query":"find files a, files b where a imports_type_only b show a.path, b.path"})
        )),
        json!([["types.ts", "api.ts"]])
    );
}

#[test]
fn schema_versions_and_roles() {
    let (_dir, a) = project(&[("empty.ts", "")]);
    let catalog = rows(&a, "predicates", json!({}));
    for (name, version, endpoints) in [
        ("rust.trait_impl", 2, ["receiver", "trait"]),
        ("rust.supertrait", 1, ["subtrait", "supertrait"]),
        ("typescript.reexport", 2, ["exporter", "origin"]),
        ("typescript.type_import", 1, ["importer", "origin"]),
        ("history.co_change", 2, ["file", "partner"]),
    ] {
        let schema = &catalog.iter().find(|r| r[0] == name).unwrap()[3];
        assert_eq!(schema["version"], version);
        assert_eq!(schema["endpoints"], json!(endpoints));
    }
}

fn ask(a: &Aperture, query: &str) -> Value {
    json!(rows(a, "ask", json!({"query":query})))
}

#[test]
fn rust_assertions_join_both_type_roles_and_keep_repeated_impls_together() {
    let (_dir, a) = project(&[(
        "src/lib.rs",
        "pub trait Convert<T> {}\npub struct Wall;\nimpl Convert<u8> for Wall {}\nimpl Convert<u16> for Wall {}\npub struct Floor;\nimpl Convert<u8> for Floor {}\n",
    )]);
    assert_eq!(
        ask(
            &a,
            "find implements_trait r, types t, types u where r.receiver = t and r.trait = u and r.occurrences > 1 show t.name, u.name, r.type_kind, r.line, r.occurrences, r.evidence_count, r.confidence, r.certain"
        ),
        json!([["Wall", "Convert", "struct", 3, 2, 2, "scoped", true]])
    );
    assert_eq!(
        ask(
            &a,
            "find implements_trait r where r.certain show r.receiver.name, r.trait.name, r.occurrences sort by r.receiver.name asc"
        ),
        json!([["Floor", "Convert", 1], ["Wall", "Convert", 2]])
    );
}

#[test]
fn reexport_assertion_joins_match_bound_verb_and_raw_evidence() {
    let (_dir, a) = project(&[
        ("api.ts", "export const x = 1;\nexport const y = 2;\n"),
        (
            "index.ts",
            "export {x} from './api';\nexport {y as other} from './api';\n",
        ),
        ("unrelated.ts", "import {x} from './api';\n"),
    ]);
    let raw = one(&a, "typescript.reexport");
    let direct = ask(
        &a,
        "find reexports r, files a, files b where r.exporter = a and r.origin = b and r.certain show a.path, b.path, r.names, r.occurrences, r.wildcard, r.certain, r.evidence_count, r.producer",
    );
    assert_eq!(
        direct,
        json!([[
            "index.ts",
            "api.ts",
            "x,y",
            2,
            false,
            true,
            raw[4].as_array().unwrap().len(),
            "typescript.reexport"
        ]])
    );
    assert_eq!(
        ask(
            &a,
            "find files a, files b where a reexports b as r show a.path, b.path, r.names, r.occurrences, r.wildcard, r.certain, r.evidence_count, r.producer"
        ),
        direct
    );
}

#[test]
fn direct_assertion_kinds_expose_endpoint_paths_and_fields() {
    let (_dir, a) = project(&[
        (
            "src/lib.rs",
            "pub trait Base {}\npub trait Paint: Base {}\n",
        ),
        ("api.ts", "export interface A {}\n"),
        ("types.ts", "import type {A} from './api';\n"),
    ]);
    assert_eq!(
        ask(
            &a,
            "find has_supertrait r show r.subtrait.name, r.supertrait.name, r.type_line, r.trait_line, r.certain"
        ),
        json!([["Paint", "Base", 2, 1, true]])
    );
    assert_eq!(
        ask(
            &a,
            "find imports_type_only r where r.mechanism = \"type-only\" show r.importer.path, r.origin.path, r.names, r.line, r.certain"
        ),
        json!([["types.ts", "api.ts", "A", 1, true]])
    );
}

#[test]
fn conditional_external_trait_keeps_the_local_impl_uncertain() {
    let (_dir, a) = project(&[
        (
            "src/lib.rs",
            "mod local;\n#[cfg(feature=\"external\")]\nuse external::Paint;\n#[cfg(not(feature=\"external\"))]\nuse local::Paint;\npub struct Wall;\nimpl Paint for Wall {}\n",
        ),
        ("src/local.rs", "pub trait Paint {}\n"),
    ]);
    let raw = one(&a, "rust.trait_impl");
    assert_eq!(raw[2]["confidence"], "heuristic", "{raw:?}");
    assert_eq!(raw[3], false);
    assert_eq!(
        ask(
            &a,
            "find implements_trait r, types t where r.receiver = t show t.name, r.trait.name, r.confidence, r.certain"
        ),
        json!([["Wall", "Paint", "heuristic", false, "possibly"]])
    );
    assert_eq!(
        ask(
            &a,
            "find implements_trait r where r.certain show r.type_name"
        ),
        json!([])
    );
}
