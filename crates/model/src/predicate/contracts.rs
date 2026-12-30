use super::*;
use serde_json::json;

#[test]
fn legacy_roles_and_explicit_arity() {
    let mut p: PredicateSchema = serde_json::from_value(json!({
        "name":"example.links","word":"links","version":1,"key":["file","function"]
    }))
    .unwrap();
    p.validate().unwrap();
    assert_eq!((p.endpoint(0), p.endpoint(1)), ("source", "target"));
    assert!(serde_json::to_value(&p).unwrap().get("endpoints").is_none());
    p.key.push("entity:team".into());
    assert!(p.validate().is_err());
    p.endpoints = vec!["path".into(), "owner".into(), "owner".into()];
    assert!(p.validate().is_err());
    p.endpoints[1] = "method".into();
    assert_eq!(p.endpoint(2), "owner");
    let row = Assertion::new(
        vec![
            "lib.rs".into(),
            "AAAAAAAAAAAAAAAA".into(),
            "compiler".into(),
        ],
        (),
    );
    let batch = PredicateBatch::complete("all", vec![row.clone()])
        .checked(&p)
        .unwrap();
    assert_eq!(batch.rows[0].key[1], "aaaaaaaaaaaaaaaa");
    assert_eq!(p.assertion_id(&row), p.assertion_id(&batch.rows[0]));
    p.symmetric = true;
    assert!(p.validate().is_err());
    p.symmetric = false;
    p.endpoints.clear();
    p.key.truncate(1);
    p.validate().unwrap();
    assert_eq!(p.endpoint(0), "source");
    p.key.clear();
    assert!(p.validate().is_err());
}

#[test]
fn qualified_keys_are_order_independent() {
    let mut p = PredicateSchema::new("example.pairs", "pairs", &["file", "file"], None);
    p.symmetric = true;
    p.fields.insert("line".into(), Scalar::Integer);
    p.fields.insert("label".into(), Scalar::Text);
    p.identity.push("line".into());
    p.defaults.insert("line".into(), 1.into());
    p.optional.insert("label".into());
    let mut a = Assertion::new(vec!["b".into(), "a".into()], ());
    a.certain = false;
    let mut b = a.clone();
    b.fields.insert("line".into(), 2.into());
    let mut c = a.clone();
    c.key.reverse();
    c.certain = true;
    c.fields.insert("line".into(), 1.into());
    c.evidence.insert("test".into());
    assert_eq!(p.assertion_id(&a), "example.pairs@1:d2cf082306ac6c3c");
    assert_eq!(p.assertion_id(&a), p.assertion_id(&c));
    assert_ne!(p.assertion_id(&a), p.assertion_id(&b));
    let run = |rows| {
        PredicateBatch::complete("all", rows)
            .checked(&p)
            .unwrap()
            .rows
    };
    let rows = run(vec![b.clone(), a.clone(), c.clone()]);
    assert_eq!(rows, run(vec![c.clone(), a.clone(), b]));
    assert_eq!(rows.len(), 2);
    assert!(rows[0].certain && !rows[1].certain);
    assert_eq!(rows[0].fields["label"], Value::Null);
    c.fields.insert("label".into(), "different".into());
    assert_eq!(p.assertion_id(&a), p.assertion_id(&c));
    assert!(
        PredicateBatch::complete("all", vec![a, c])
            .checked(&p)
            .is_err()
    );
    p.identity.push("label".into());
    assert!(p.validate().is_err());
}

#[test]
fn recursive_types_are_checked_in_rows_and_defaults() {
    let mut p = PredicateSchema::new("example.notes", "notes", &["file"], None);
    let row = Assertion::new(vec!["lib.rs".into()], ());
    let id = p.assertion_id(&row);
    let schema = json!({"collection":{"record":{
        "owner":{"entity_ref":"function"},
        "reason":{"sum":{"link":{"assertion_ref":"example.notes"},"text":{"scalar":"text"}}}
    }}});
    let ty: FieldType = serde_json::from_value(schema.clone()).unwrap();
    assert_eq!(serde_json::to_value(&ty).unwrap(), schema);
    p.structured.insert("details".into(), ty);
    p.optional.insert("details".into());
    let check = |p: &PredicateSchema, row| PredicateBatch::complete("all", vec![row]).checked(p);
    assert_eq!(
        check(&p, row.clone()).unwrap().rows[0].fields["details"],
        Value::Null
    );
    let owner = "00000000000000ab";
    let good =
        json!([{"owner":owner,"reason":{"link":id}},{"owner":owner,"reason":{"text":"here"}}]);
    for bad in [
        json!([{"owner":"bad","reason":{"link":id}}]),
        json!([{"owner":owner,"reason":{"link":id.replace("notes","other")}}]),
        json!([{"owner":owner,"reason":{"text":5}}]),
        json!([{"owner":owner,"reason":{"text":"hi","link":id}}]),
        json!([{"owner":owner,"reason":{"unknown":"hi"}}]),
        json!([{"owner":owner,"reason":{"link":id},"extra":0}]),
        json!([{"owner":owner}]),
        json!({}),
    ] {
        let mut bad_row = row.clone();
        bad_row.fields.insert("details".into(), bad);
        assert!(check(&p, bad_row).is_err());
    }
    p.optional.clear();
    p.defaults.insert("details".into(), good.clone());
    assert_eq!(check(&p, row).unwrap().rows[0].fields["details"], good);
    p.defaults.insert("details".into(), json!([false]));
    assert!(p.validate().is_err());
}

#[test]
fn evolution_requires_backfill_or_new_namespace() {
    let old = PredicateSchema::new("example.tags", "tags", &["file"], Some(Scalar::Text));
    let row = Assertion::new(vec!["main".into()], "tag");
    let mut new = old.clone();
    new.endpoints.push("source".into());
    new.fields.insert("count".into(), Scalar::Integer);
    assert!(new.check_evolution(&old).is_err());
    new.defaults.insert("count".into(), 0.into());
    new.structured.insert(
        "items".into(),
        FieldType::Collection(Box::new(FieldType::Scalar(Scalar::Text))),
    );
    new.optional.insert("items".into());
    new.check_evolution(&old).unwrap();
    assert_eq!(old.assertion_id(&row), new.assertion_id(&row));
    assert!(old.check_evolution(&new).is_err());
    let mut changed = new.clone();
    changed.defaults.insert("count".into(), 1.into());
    assert!(changed.check_evolution(&new).is_err());
    changed = new.clone();
    changed.identity.push("count".into());
    assert!(changed.check_evolution(&new).is_err());
    changed.version += 1;
    // A scalar property must still have one value per entity, even after
    // a version bump. Move to a relation before extending the identity.
    assert!(changed.check_evolution(&new).is_err());
    changed.value = None;
    let mut unversioned = changed.clone();
    unversioned.version = new.version;
    unversioned.validate().unwrap();
    assert!(unversioned.check_evolution(&new).is_err());
    changed.check_evolution(&new).unwrap();
    assert!(new.check_evolution(&changed).is_err());
    let migrated = Assertion::new(row.key.clone(), ());
    assert_ne!(new.assertion_id(&row), changed.assertion_id(&migrated));
    changed.name = "example.other".into();
    assert!(changed.check_evolution(&new).is_err());
}

#[test]
fn duplicate_keys_merge_evidence_and_distinct_values_conflict() {
    let mut p = PredicateSchema::new("example.pairs", "pairs", &["file", "file"], None);
    p.symmetric = true;
    p.fields.insert("n".into(), Scalar::Integer);
    p.defaults.insert("n".into(), 0.into());
    let mut a = Assertion::new(vec!["a".into(), "b".into()], ());
    a.certain = false;
    a.evidence.insert("source a".into());
    let mut b = a.clone();
    b.evidence = ["source b".into()].into();
    b.certain = true;
    b.key.reverse();
    b.fields.insert("n".into(), 0.into());
    let batch = PredicateBatch::complete("all", vec![a.clone(), b.clone()])
        .checked(&p)
        .unwrap();
    assert_eq!(batch.rows.len(), 1);
    assert!(batch.rows[0].certain);
    assert_eq!(batch.rows[0].evidence.len(), 2);
    b.fields.insert("n".into(), 1.into());
    for rows in [vec![a.clone(), b.clone()], vec![b, a]] {
        assert!(PredicateBatch::complete("all", rows).checked(&p).is_err());
    }
    p.defaults.insert("n".into(), "invalid".into());
    assert!(p.validate().is_err());
}
#[test]
fn coverage_and_type_are_mandatory() {
    let p = PredicateSchema::new("example.score", "score", &["file"], Some(Scalar::Integer));
    for coverage in [CoverageStatus::Partial, CoverageStatus::Unknown] {
        let mut b = PredicateBatch::complete("all", vec![]);
        b.coverage = coverage;
        assert!(b.checked(&p).is_err());
    }
    let b = PredicateBatch::complete("all", vec![Assertion::new(vec!["a".into()], true)]);
    assert!(b.checked(&p).is_err());
    assert!(serde_json::from_str::<PredicateBatch>(r#"{"scope":"all","rows":[]}"#).is_err());
}
