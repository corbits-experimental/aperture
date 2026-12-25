use aperture_store_api::*; use aperture_store_redb::*;
#[test] fn facts() { let d = tempfile::tempdir().unwrap(); let p = d.path().join("f.redb"); { let s = RedbFacts::open(&p, &Default::default()).unwrap(); aperture_testkit::fact_store(&s); } assert_eq!(RedbFacts::open(&p, &Default::default()).unwrap().meta("a").unwrap(), Some(b"3".to_vec())); }
