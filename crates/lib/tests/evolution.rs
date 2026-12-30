mod common;
use aperture_lib::{
    Aperture,
    model::*,
    module_api::{Analysis, AnalysisContext, Manifest},
    modules, stores,
};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};

struct Producer(PredicateSchema);
impl Analysis for Producer {
    fn manifest(&self) -> Manifest {
        Manifest::new("evolution", "Schema evolution fixture").predicate(self.0.clone())
    }
    fn run(&self, _: &AnalysisContext) -> Result<Report> {
        unreachable!()
    }
    fn produce(&self, cx: &AnalysisContext, schema: &PredicateSchema) -> Result<PredicateBatch> {
        cx.cached_batch(schema, &"unchanged inputs", || {
            Ok(PredicateBatch::complete(
                "all",
                vec![Assertion::new(vec!["a.ts".into()], schema.version)],
            ))
        })
    }
}

fn open(root: &Path, schema: &PredicateSchema) -> Aperture {
    let mut m = modules();
    m.analyses.push(Arc::new(Producer(schema.clone())));
    let config = aperture_lib::read_config(root).unwrap();
    let storage = stores(root, &config).unwrap();
    let a = Aperture::with(root, config, m, storage).unwrap();
    a.refresh().unwrap();
    a
}

fn inspect(a: &Aperture, params: Value) -> Result<Report> {
    a.analyze("predicates", params.as_object().unwrap())
}

fn rows(report: Report) -> Vec<Vec<Value>> {
    let Shape::Table { rows, .. } = report.shape else {
        panic!()
    };
    rows
}

fn schema() -> PredicateSchema {
    PredicateSchema::new(
        "example.points",
        "fixture_points",
        &["file"],
        Some(Scalar::Integer),
    )
}

#[test]
fn catalog_check_accepts_defaults_and_rejects_incompatible_changes() {
    let dir = tempfile::tempdir().unwrap();
    common::write(dir.path(), &[("a.ts", "export {};")]);
    let old = schema();
    let mut new = old.clone();
    new.fields.insert("weight".into(), Scalar::Integer);
    new.defaults.insert("weight".into(), json!(7));
    let a = open(dir.path(), &new);
    let report = inspect(&a, json!({"previous":serde_json::to_string(&old).unwrap()})).unwrap();
    assert_eq!(
        json!(rows(report)),
        json!([["example.points", 1, 1, "compatible"]])
    );
    let batch = inspect(&a, json!({"name":old.name})).unwrap();
    assert_eq!(rows(batch)[0][2]["weight"], 7);
    let mut prior = new.clone();
    prior.defaults.insert("weight".into(), json!(8));
    let e = inspect(&a, json!({"name":old.name,"previous":prior})).unwrap_err();
    assert!(e.to_string().contains("incompatible"), "{e}");
    for params in [
        json!({"previous":"{"}),
        json!({"previous":old,"name":"history.co_change"}),
        json!({"previous":{"name":"missing","version":1,"word":"missing","key":["file"]}}),
    ] {
        assert!(inspect(&a, params).is_err());
    }
}

#[test]
fn version_change_invalidates_persistent_batches() {
    let dir = tempfile::tempdir().unwrap();
    common::write(dir.path(), &[("a.ts", "export {};")]);
    let old = schema();
    let read = |a: &Aperture| inspect(a, json!({"name":old.name})).unwrap();
    let catalog = {
        let a = open(dir.path(), &old);
        assert_eq!(rows(read(&a))[0][1], 1);
        rows(inspect(&a, json!({})).unwrap())
            .into_iter()
            .find(|r| r[0] == old.name)
            .unwrap()[3]
            .clone()
    };
    let reused = |r: &Report| r.notes.iter().any(|n| n == "reused producer batch");
    assert!(reused(&read(&open(dir.path(), &old))));
    let mut new = old.clone();
    new.version = 2;
    let a = open(dir.path(), &new);
    let check = inspect(&a, json!({"previous":catalog})).unwrap();
    assert_eq!(rows(check)[0][3], "migration_required");
    let fresh = read(&a);
    assert!(!reused(&fresh));
    assert_eq!(rows(fresh)[0][1], 2);
    assert!(reused(&read(&a)));
}
