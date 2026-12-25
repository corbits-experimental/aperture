use aperture_store_api::*; use aperture_store_tsink::*;
#[test] fn metrics() { let d = tempfile::tempdir().unwrap(); { aperture_testkit::metric_store(&TsinkMetrics::open(d.path()).unwrap()); } assert_eq!(TsinkMetrics::open(d.path()).unwrap().series("cc", "a").unwrap(), [(1, 4.0)], "persists") }
