//! Compare restart work and results independently of wall time.
mod common;
use aperture_lib::{Aperture, model::Shape};
use common::write;
use serde_json::{Value, json};
use std::path::Path;

fn reopen(root: &Path) -> Aperture {
    let a = Aperture::open(root, Default::default()).unwrap();
    a.refresh().unwrap();
    a
}
fn check(a: &Aperture, query: &str, work: &str) -> Value {
    let ask = |materialize| {
        let params = json!({"query":query,"explain":true,"materialize":materialize});
        let r = a.analyze("ask", params.as_object().unwrap()).unwrap();
        if materialize {
            assert!(
                r.notes
                    .iter()
                    .any(|n| n.starts_with("derived.") && n.contains(work)),
                "{query}: expected {work}, got {:?}",
                r.notes
            );
        }
        let Shape::Table { rows, .. } = r.shape else {
            panic!()
        };
        json!(rows)
    };
    let result = ask(true);
    assert_eq!(result, ask(false), "{query}");
    result
}
const CLOSURE: &str = "derive reach = count find files f, files g where f reexports+ g; find files f where f.path = \"a.ts\" show f.reach";
const VERIFIED: &str = "0 owners visited, 0 closure nodes, verified restart";
#[test]
fn restart_then_patch_reverse_closure_and_miss_edits() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(
        root,
        &[
            ("a.ts", "export * from './b';\n"),
            ("b.ts", "export * from './c';\n"),
            ("c.ts", "export {};\n"),
            ("d.ts", "export {};\n"),
            ("e.ts", "export {};\n"),
        ],
    );
    let first = check(&reopen(root), CLOSURE, "5 closure nodes");
    {
        let a = reopen(root);
        assert_eq!(check(&a, CLOSURE, VERIFIED), first);
        write(root, &[("b.ts", "export const b=2;\n")]);
        a.refresh().unwrap();
        let edited = check(
            &a,
            CLOSURE,
            "0 shards read, 3 owners visited, 3 closure nodes",
        );
        assert_ne!(first, edited);
    }
    let a = reopen(root);
    check(&a, CLOSURE, VERIFIED);
    write(root, &[("b.ts", "export * from './d';\n")]);
    a.refresh().unwrap();
    write(root, &[("d.ts", "export * from './e';\n")]);
    a.refresh().unwrap();
    check(&a, CLOSURE, "5 owners visited");
    drop(a);
    std::fs::remove_file(root.join("d.ts")).unwrap();
    check(&reopen(root), CLOSURE, "4 owners visited");
    check(&reopen(root), CLOSURE, VERIFIED);
}
#[test]
fn equality_buckets_restore_before_first_edit() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    for i in 0..12 {
        std::fs::write(
            root.join(format!("{i}.ts")),
            "export {};\n".repeat(1 + i / 2),
        )
        .unwrap();
    }
    let q = "derive peers = count find files f, files g where f.lines = g.lines; find files f where f.peers > 0 show f.path, f.peers sort by f.path asc";
    let first = check(&reopen(root), q, "12 owners visited");
    let a = reopen(root);
    assert_eq!(check(&a, q, VERIFIED), first);
    write(root, &[("0.ts", "export {};\nexport {};\n")]);
    a.refresh().unwrap();
    assert_eq!(check(&a, q, "0 shards read, 4 owners visited")[0][1], 3);
}
#[test]
fn mixed_containment_tracks_added_and_removed_members() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(
        root,
        &[
            ("one.ts", "function x() {}\n"),
            ("two.ts", "function y() {}\n"),
            ("three.ts", "export {};\n"),
        ],
    );
    let q = "derive membershere = count find files f, functions g where g in f; find files f where f.membershere > 0 show f.path, f.membershere sort by f.path asc";
    let first = check(&reopen(root), q, "3 owners visited");
    let a = reopen(root);
    assert_eq!(check(&a, q, VERIFIED), first);
    write(root, &[("one.ts", "function z() {}\nfunction w() {}\n")]);
    a.refresh().unwrap();
    assert_eq!(check(&a, q, "1 owners visited")[0][1], 2);
}

#[test]
fn correlated_count_observes_target_changes_and_negation() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(
        root,
        &[
            ("a.ts", "export * from './b';\n"),
            ("b.ts", "export {};\n"),
            ("c.ts", "export {};\n"),
        ],
    );
    let q = "derive missing = find files f where count(files g where f reexports g and g.lines > 1) = 0; find files f where f.missing show f.path sort by f.path asc";
    let first = check(&reopen(root), q, "3 owners visited");
    let a = reopen(root);
    assert_eq!(check(&a, q, VERIFIED), first);
    write(root, &[("b.ts", "export {};\nexport {};\n")]);
    a.refresh().unwrap();
    assert_eq!(
        check(&a, q, "2 owners visited"),
        json!([["b.ts"], ["c.ts"]])
    );
}

#[test]
fn mixed_equality_revisits_only_matching_file() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(
        root,
        &[
            ("a.ts", "function a() {}\n"),
            ("b.ts", "function b() {}\n"),
            ("c.ts", "export {};\n"),
        ],
    );
    let q = "derive owned = count find files f, functions g where g.path = f.path; find files f where f.owned >= 0 show f.path, f.owned sort by f.path asc";
    let first = check(&reopen(root), q, "3 owners visited");
    let a = reopen(root);
    assert_eq!(check(&a, q, VERIFIED), first);
    write(root, &[("a.ts", "export {};\n")]);
    a.refresh().unwrap();
    assert_eq!(check(&a, q, "1 owners visited")[0][1], 0);
}

#[test]
fn missing_and_overwritten_records_force_validation() {
    // Collect records by observing writes so this test is independent of
    // the engine's physical key format and the hash of the checked plan.
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(root, &[("a.ts", "export {};\n"), ("b.ts", "export {};\n")]);
    let query = "derive sized = find files f where f.lines = 1; find files f where f.sized show f.path sort by f.path asc";
    let a = reopen(root);
    let facts = &a.stores().facts;
    let keys = || {
        let set = std::cell::RefCell::new(std::collections::BTreeSet::new());
        facts
            .retain(&|key| {
                set.borrow_mut().insert(*key);
                true
            })
            .unwrap();
        set.into_inner()
    };
    let before = keys();
    let expected = check(&a, query, "2 owners visited");
    let added: Vec<_> = keys().difference(&before).copied().collect();
    assert!(added.len() >= 2);
    let records = facts.get_many(&added).unwrap();
    // The smallest owner record is shorter than the checkpoint with
    // its 64 partition descriptors. Replace it with a different valid record.
    let mut entries: Vec<_> = added
        .into_iter()
        .zip(records.into_iter().map(Option::unwrap))
        .collect();
    entries.sort_by_key(|e| e.1.len());
    let key = entries[0].0;
    facts.put_many(&[(key, entries[1].1.clone())]).unwrap();
    drop(a);
    let a = reopen(root);
    assert_eq!(check(&a, query, "2 owners visited"), expected);
    assert_eq!(a.stores().facts.retain(&|k| *k != key).unwrap(), 1);
    drop(a);
    assert_eq!(check(&reopen(root), query, "2 owners visited"), expected);
    assert_eq!(check(&reopen(root), query, VERIFIED), expected);
}

#[test]
fn test_configuration_is_part_of_restart_identity() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(root, &[("a.ts", "export {};\n"), ("b.ts", "export {};\n")]);
    let query = "derive istesthere = find files f where f.is_test; find files f where f.istesthere show f.path sort by f.path asc";
    let configured = |path: &str| {
        let mut config = aperture_lib::module_api::toml_value::Config::default();
        config.tests.paths = vec![path.into()];
        let a = Aperture::open(
            root,
            aperture_lib::Options {
                config: Some(config),
                ..Default::default()
            },
        )
        .unwrap();
        a.refresh().unwrap();
        a
    };
    assert_eq!(
        check(&configured("a.ts"), query, "2 owners visited"),
        json!([["a.ts"]])
    );
    assert_eq!(
        check(&configured("b.ts"), query, "2 owners visited"),
        json!([["b.ts"]])
    );
    assert_eq!(
        check(&configured("b.ts"), query, VERIFIED),
        json!([["b.ts"]])
    );
}
