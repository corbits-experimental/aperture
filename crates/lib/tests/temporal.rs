mod common;
use aperture_lib::{Aperture, memory_stores, model::*, module_api::*, modules};
use common::*;
use serde_json::{Value, json};
use std::sync::Arc;

fn rows(a: &Aperture, query: &str) -> Value {
    let r = a
        .analyze("ask", json!({"query": query}).as_object().unwrap())
        .unwrap_or_else(|e| panic!("{query}: {e}"));
    let Shape::Table { rows, .. } = r.shape else {
        panic!()
    };
    json!(rows)
}

#[test]
fn compare_matching_entities_before_sort_and_limit() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let short = "export const a = 1;\n";
    let long = "export const a = 1;\nexport const b = 2;\n";
    write(
        root,
        &[
            ("grow.ts", short),
            ("shrink.ts", long),
            ("same.ts", short),
            ("old.ts", "export const moved = 1;\n"),
        ],
    );
    git(root, &["init", "-q", "-b", "main"]);
    commit(root, "base");
    git(root, &["checkout", "-qb", "feature"]);
    git(root, &["mv", "old.ts", "moved.ts"]);
    write(
        root,
        &[
            ("grow.ts", long),
            ("shrink.ts", short),
            ("new.ts", "export const fresh = 3;\n"),
        ],
    );
    commit(root, "edit");
    let a = open(root);
    assert_eq!(
        rows(
            &a,
            r#"find files f where f.lines increased since "main" show f.path, previous(f.lines), f.lines"#
        ),
        json!([["grow.ts", 1, 2]])
    );
    assert_eq!(
        rows(
            &a,
            r#"find files f where f.lines decreased since "main" show f.path"#
        ),
        json!([["shrink.ts"]])
    );
    assert_eq!(
        rows(
            &a,
            r#"find files f where f.lines changed since "main" and f.lines > 1 sort by f.lines limit 1 show f.path"#
        ),
        json!([["grow.ts"]])
    );
    assert_eq!(
        rows(
            &a,
            r#"find files f where f.path changed since "main" show f.path, previous(f.path)"#
        ),
        json!([["moved.ts", "old.ts"]])
    );
    assert_eq!(
        rows(&a, r#"find files f new since "main" show f.path"#),
        json!([["new.ts"]])
    );
    assert_eq!(
        rows(&a, r#"find files f gone since "main" show f.path"#),
        json!([])
    );
    assert_eq!(
        rows(
            &a,
            r#"find files f where f.path = "f.lines increased since" show f.path"#
        ),
        json!([])
    );
    for condition in [
        r#"f.path increased since "main""#,
        "f.lines decreased since main",
        r#"f.lines changed since "main" gone since "main""#,
        r#"f.lines increased since "main" show previous(f.path)"#,
        r#"f.lines increased since "main" + 1"#,
    ] {
        let query = format!("find files f where {condition}");
        assert!(
            a.analyze("ask", json!({"query":query}).as_object().unwrap())
                .is_err(),
            "{query}"
        );
    }
}

#[test]
fn current_only_properties_are_rejected_before_execution() {
    struct Current;
    impl Analysis for Current {
        fn manifest(&self) -> Manifest {
            Manifest::new("counter", "Counter").predicate(PredicateSchema::new(
                "current.counter",
                "counter",
                &["file"],
                Some(Scalar::Integer),
            ))
        }
        fn run(&self, _: &AnalysisContext) -> Result<Report> {
            panic!()
        }
        fn produce(&self, _: &AnalysisContext, _: &PredicateSchema) -> Result<PredicateBatch> {
            panic!()
        }
    }
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(root, &[("a.ts", "export const a = 1;\n")]);
    let mut m = modules();
    m.analyses.push(Arc::new(Current));
    let a = Aperture::with(
        root,
        aperture_lib::read_config(root).unwrap(),
        m,
        memory_stores(root),
    )
    .unwrap();
    a.refresh().unwrap();
    for query in [
        r#"find files f where f.counter increased since "main""#,
        r#"find files f where f.lines increased since "missing" or f.counter changed since "HEAD" show previous(f.counter)"#,
        r#"find files f where f.lines decreased since "main" show f.counter"#,
    ] {
        let e = a
            .analyze("ask", json!({"query":query}).as_object().unwrap())
            .unwrap_err();
        assert!(e.to_string().contains("current.counter"), "{e}");
    }
}

#[test]
fn current_registration_does_not_grant_snapshot_trust() {
    struct Score;
    impl Analysis for Score {
        fn manifest(&self) -> Manifest {
            Manifest::new("score", "Score").predicate(PredicateSchema::new(
                "safe.score",
                "points",
                &["file"],
                Some(Scalar::Integer),
            ))
        }
        fn snapshot_safe(&self, _: &str) -> bool {
            true
        }
        fn run(&self, _: &AnalysisContext) -> Result<Report> {
            panic!()
        }
        fn produce(&self, _: &AnalysisContext, _: &PredicateSchema) -> Result<PredicateBatch> {
            panic!()
        }
    }
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(root, &[("a.ts", "export const a = 1;\n")]);
    git(root, &["init", "-q"]);
    commit(root, "base");
    write(
        root,
        &[("a.ts", "export const a = 1;\nexport const b = 2;\n")],
    );
    let mut m = modules();
    m.analyses.push(Arc::new(Score));
    let a = Aperture::with(
        root,
        aperture_lib::read_config(root).unwrap(),
        m,
        memory_stores(root),
    )
    .unwrap();
    a.refresh().unwrap();
    let query = r#"find files f where f.points increased since "HEAD" show f.path"#;
    let err = a
        .analyze("ask", json!({"query":query}).as_object().unwrap())
        .unwrap_err();
    assert!(err.to_string().contains("trusted"), "{err}");
}

#[test]
fn unknown_values_cannot_prove_a_change() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(root, &[("a.ts", "export function shown() {}\n")]);
    git(root, &["init", "-q"]);
    commit(root, "base");
    let a = open(root);
    assert_eq!(
        rows(
            &a,
            r#"find functions f where f.public changed since "HEAD" show f.name, previous(f.public), f.public"#
        ),
        json!([["shown", "unknown", "unknown", "possibly"]])
    );
}

#[test]
fn assertion_fields_follow_stable_identity() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(
        root,
        &[
            ("api.ts", "export const x = 1, y = 2;\n"),
            ("index.ts", "export {x} from './api';\n"),
        ],
    );
    git(root, &["init", "-q"]);
    commit(root, "base");
    write(
        root,
        &[(
            "index.ts",
            "export {x} from './api';\nexport {y} from './api';\n",
        )],
    );
    let a = open(root);
    assert_eq!(
        rows(
            &a,
            r#"find reexports r where r.occurrences increased since "HEAD" show previous(r.occurrences), r.occurrences"#
        ),
        json!([[1, 2]])
    );
    let query = r#"find reexports r where r.occurrences increased since "HEAD" and r.names changed since "HEAD" show previous(r.names), r.evidence, previous(r.occurrences), r.occurrences, r.names"#;
    let result = a
        .analyze("ask", json!({"query":query}).as_object().unwrap())
        .unwrap();
    let Shape::Table { columns, rows } = result.shape else {
        panic!()
    };
    assert_eq!(
        columns,
        [
            "previous(r.names)",
            "r.evidence",
            "previous(r.occurrences)",
            "r.occurrences",
            "r.names"
        ]
    );
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0][0], "x");
    assert_eq!(rows[0][1].as_array().unwrap().len(), 2);
    assert_eq!(&rows[0][2..], &[json!(1), json!(2), json!("x,y")]);
    let query = r#"find reexports r where r.evidence changed since "HEAD""#;
    assert!(
        a.analyze("ask", json!({"query":query}).as_object().unwrap())
            .is_err()
    );
}

#[test]
fn revisions_are_scoped_to_each_field() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let first = "export const a = 1;\n";
    let second = "export const a = 1;\nexport const b = 2;\n";
    write(root, &[("original.ts", first)]);
    git(root, &["init", "-q"]);
    commit(root, "base");
    git(root, &["mv", "original.ts", "moved.ts"]);
    commit(root, "rename");
    write(root, &[("moved.ts", second)]);
    let a = open(root);
    assert_eq!(
        rows(
            &a,
            r#"find files f where f.lines increased since "HEAD" and f.path changed since "HEAD^" show previous(f.path), f.lines, previous(f.lines), f.path"#
        ),
        json!([["original.ts", 2, 1, "moved.ts"]])
    );
    assert_eq!(
        rows(
            &a,
            r#"find files f where f.path changed since "HEAD^" and f.path changed since "HEAD" show f.path"#
        ),
        json!([])
    );
    assert_eq!(
        rows(
            &a,
            r#"find files f where f.path changed since "HEAD^" or f.path changed since "HEAD" show f.path"#
        ),
        json!([["moved.ts"]])
    );
    let q = r#"find files f where f.path changed since "HEAD^" or f.path changed since "HEAD" show previous(f.path)"#;
    let e = a
        .analyze("ask", json!({"query":q}).as_object().unwrap())
        .unwrap_err();
    assert!(e.to_string().contains("ambiguous"), "{e}");
}
