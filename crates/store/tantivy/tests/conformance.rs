use aperture_store_api::*; use aperture_store_tantivy::*;
#[test] fn text() { let d = tempfile::tempdir().unwrap(); { aperture_testkit::text_index(&TantivyText::open(d.path(), &Default::default()).unwrap()); } assert_eq!(TantivyText::open(d.path(), &Default::default()).unwrap().search("renamed", &[], 3).unwrap().len(), 1, "persists") }
