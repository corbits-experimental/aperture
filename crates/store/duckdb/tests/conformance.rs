use aperture_store_api::*; use aperture_store_duckdb::*;
#[test] fn metrics() { let d = tempfile::tempdir().unwrap(); { aperture_testkit::metric_store(&DuckMetrics::open(&d.path().join("m.duckdb")).unwrap()); } assert_eq!(DuckMetrics::open(&d.path().join("m.duckdb")).unwrap().series("cc", "a").unwrap(), [(1, 4.0)], "persists") }
