//! Exercise producer contracts through the public catalog and query language.
mod common;
use aperture_lib::{
    Aperture, memory_stores,
    model::*,
    module_api::{Analysis, AnalysisContext, Manifest},
    modules,
};
use serde_json::{Value, json};
use std::sync::Arc;

fn measurements() -> PredicateSchema {
    let mut p = PredicateSchema::new("fixture.measurement", "measurements", &["file"], None);
    p.fields.insert("metric".into(), Scalar::Integer);
    p
}

fn routes() -> PredicateSchema {
    let mut p = PredicateSchema::new("fixture.route", "routes", &["file", "file", "file"], None);
    p.endpoints = ["origin", "via", "destination"].map(String::from).into();
    p.fields = [
        ("lane".into(), Scalar::Integer),
        ("note".into(), Scalar::Text),
    ]
    .into();
    p.identity.push("lane".into());
    p.optional.insert("owner".into());
    p.optional.insert("note".into());
    p.structured = [
        ("owner".into(), FieldType::EntityRef("file".into())),
        (
            "witness".into(),
            FieldType::AssertionRef(measurements().name),
        ),
        (
            "details".into(),
            FieldType::Record(
                [
                    ("label".into(), FieldType::Scalar(Scalar::Text)),
                    (
                        "samples".into(),
                        FieldType::Collection(Box::new(FieldType::Scalar(Scalar::Number))),
                    ),
                ]
                .into(),
            ),
        ),
        (
            "outcome".into(),
            FieldType::Sum(
                [
                    ("ok".into(), FieldType::Scalar(Scalar::Boolean)),
                    ("reason".into(), FieldType::Scalar(Scalar::Text)),
                ]
                .into(),
            ),
        ),
        (
            "counts".into(),
            FieldType::Collection(Box::new(FieldType::Scalar(Scalar::Integer))),
        ),
    ]
    .into();
    p
}

fn measurement(path: &str, metric: i64) -> Assertion {
    let mut row = Assertion::new(vec![path.into()], ());
    row.certain = path != "a.ts";
    row.fields.insert("metric".into(), metric.into());
    row
}

fn route(lane: i64) -> Assertion {
    let mut row = Assertion::new(vec!["a.ts".into(), "b.ts".into(), "c.ts".into()], ());
    row.fields = [
        ("lane".into(), json!(lane)),
        ("owner".into(), json!("d.ts")),
        (
            "witness".into(),
            json!(measurements().assertion_id(&measurement("b.ts", 42))),
        ),
        (
            "details".into(),
            json!({"label":"edge","samples":[0.25,1.5]}),
        ),
        ("outcome".into(), json!({"ok":true})),
        ("counts".into(), json!([2, 5])),
    ]
    .into();
    row
}

struct Fixture(Vec<Assertion>);
impl Analysis for Fixture {
    fn manifest(&self) -> Manifest {
        // The referenced predicate is declared after the referencing predicate.
        Manifest::new("fixture", "Routes")
            .predicate(routes())
            .predicate(measurements())
    }
    fn run(&self, _: &AnalysisContext) -> Result<Report> {
        unreachable!()
    }
    fn produce(&self, _: &AnalysisContext, schema: &PredicateSchema) -> Result<PredicateBatch> {
        let rows = match schema.name.as_str() {
            "fixture.route" => self.0.clone(),
            "fixture.measurement" => vec![measurement("a.ts", 11), measurement("b.ts", 42)],
            _ => unreachable!(),
        };
        Ok(PredicateBatch::complete("all files", rows))
    }
}

fn project(rows: Vec<Assertion>) -> (tempfile::TempDir, Aperture) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    common::write(
        root,
        &[
            ("a.ts", "export {};"),
            ("b.ts", "export {};"),
            ("c.ts", "export {};"),
            ("d.ts", "export {};"),
        ],
    );
    let mut m = modules();
    m.analyses.push(Arc::new(Fixture(rows)));
    let a = Aperture::with(root, Default::default(), m, memory_stores(root)).unwrap();
    a.refresh().unwrap();
    (dir, a)
}

fn table(a: &Aperture, analysis: &str, params: Value) -> Result<Value> {
    let report = a.analyze(analysis, params.as_object().unwrap())?;
    let Shape::Table { rows, .. } = report.shape else {
        panic!()
    };
    Ok(json!(rows))
}

fn ask(a: &Aperture, query: &str) -> Result<Value> {
    table(a, "ask", json!({"query":query}))
}

#[test]
fn same_endpoints_preserve_distinct_identities_and_certainty() {
    let mut first = route(1);
    first.evidence.insert("direct".into());
    let mut duplicate = first.clone();
    duplicate.certain = false;
    duplicate.evidence = ["indirect".into()].into();
    let mut second = route(2);
    second.certain = false;
    second.fields.insert("note".into(), json!("candidate"));
    second
        .fields
        .insert("outcome".into(), json!({"reason":"unconfirmed"}));
    let ids = [
        routes().assertion_id(&first),
        routes().assertion_id(&second),
    ];
    assert_ne!(ids[0], ids[1]);
    let (_dir, a) = project(vec![second, duplicate, first]);
    let raw = table(&a, "predicates", json!({"name":"fixture.route"})).unwrap();
    assert_eq!(raw.as_array().unwrap().len(), 2);
    assert_eq!(raw[0][2].get("note"), Some(&Value::Null));
    assert_eq!(raw[0][4], json!(["direct", "indirect"]));
    assert_eq!(ask(&a,"find routes r show r.lane, r.assertion_id, r.note, r.outcome, r.certain, r.evidence_count sort by r.lane asc").unwrap(),
        json!([[1,ids[0],"unknown",{"ok":true},true,2,"yes"],
               [2,ids[1],"candidate",{"reason":"unconfirmed"},false,0,"possibly"]]));
    assert_eq!(ask(&a,"find routes r where r.certain show r.origin.path, r.via.path, r.destination.path, r.details, r.counts").unwrap(),
        json!([["a.ts","b.ts","c.ts",{"label":"edge","samples":[0.25,1.5]},[2,5]]]));
}

#[test]
fn conflicting_payload_for_one_identity_fails_before_projection() {
    let mut conflict = route(1);
    conflict.certain = false;
    conflict.fields.insert("counts".into(), json!([2, 6]));
    let (_dir, a) = project(vec![route(1), conflict]);
    let err = ask(&a, "find routes r show r.lane").unwrap_err();
    assert!(err.to_string().contains("conflicting values"), "{err}");
}

#[test]
fn references_navigate_to_the_selected_file_and_assertion() {
    let (_dir, a) = project(vec![route(1)]);
    assert_eq!(
        ask(&a, "find routes r show r.owner.path, r.witness.metric").unwrap(),
        json!([["d.ts", 42]])
    );
}

#[test]
fn dangling_references_do_not_silently_drop_rows() {
    // Both references are well-typed. c.ts exists but has no measurement.
    let missing = measurements().assertion_id(&measurement("c.ts", 0));
    for (field, id, query) in [
        ("owner", "missing.ts", "find routes r show r.owner.path"),
        (
            "witness",
            missing.as_str(),
            "find routes r show r.witness.metric",
        ),
    ] {
        let mut row = route(1);
        row.fields.insert(field.into(), json!(id));
        let (_dir, a) = project(vec![row]);
        let err = ask(&a, query).unwrap_err();
        assert!(err.to_string().contains(id), "{field}: {err}");
    }
}

#[test]
fn tentative_witnesses_and_missing_references_cannot_prove_matches() {
    let mut row = route(1);
    row.fields.remove("owner");
    row.fields.insert(
        "witness".into(),
        json!(measurements().assertion_id(&measurement("a.ts", 11))),
    );
    let (_dir, a) = project(vec![row]);
    assert_eq!(
        ask(&a, "find routes r where r.witness.metric > 10 show r.lane").unwrap(),
        json!([[1, "possibly"]])
    );
    let result = ask(
        &a,
        "find routes r, files f where f.path = \"d.ts\" and not r.owner = f show f.path",
    )
    .unwrap();
    assert_eq!(result, json!([["d.ts", "possibly"]]));
    let result=ask(&a,"derive observed = find routes r yield { item: r, value_read: r.witness.metric }; find observed o show o.value_read, o.provenance").unwrap();
    assert_eq!(result[0][0], "unknown");
    assert_eq!(result[0][1]["steps"].as_object().unwrap().len(), 3);
}

#[test]
fn unused_references_are_lazy_and_repeated_navigation_shares_a_batch() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Counted(Arc<AtomicUsize>);
    impl Analysis for Counted {
        fn manifest(&self) -> Manifest {
            Fixture(vec![]).manifest()
        }
        fn run(&self, _: &AnalysisContext) -> Result<Report> {
            unreachable!()
        }
        fn produce(&self, cx: &AnalysisContext, s: &PredicateSchema) -> Result<PredicateBatch> {
            if s.name == "fixture.measurement" {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
            Fixture(vec![route(1)]).produce(cx, s)
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    common::write(
        root,
        &[
            ("a.ts", "export {};"),
            ("b.ts", "export {};"),
            ("c.ts", "export {};"),
            ("d.ts", "export {};"),
        ],
    );
    let mut m = modules();
    let count = Arc::new(AtomicUsize::new(0));
    m.analyses.push(Arc::new(Counted(count.clone())));
    let a = Aperture::with(root, Default::default(), m, memory_stores(root)).unwrap();
    a.refresh().unwrap();
    assert_eq!(ask(&a, "find routes r show r.lane").unwrap(), json!([[1]]));
    assert_eq!(count.load(Ordering::Relaxed), 0);
    assert_eq!(
        ask(
            &a,
            "find routes r where r.witness.metric > 0 show r.witness.metric, r.witness.certain"
        )
        .unwrap(),
        json!([[42, true]])
    );
    assert_eq!(count.load(Ordering::Relaxed), 1);
}
