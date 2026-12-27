use aperture_store_api::*; use aperture_store_redb::*;
/// The file gives back the room of what was dropped when it is opened next.
#[test] fn what_was_dropped_takes_no_room() {
    let d = tempfile::tempdir().unwrap(); let p = d.path().join("f.redb");
    let k = |b: u8, extractor| FactKey { blob: aperture_model::BlobId([b; 20]), extractor };
    let noise = |b: u8| (0..200_000u64).map(|i| (aperture_model::mix(i << 8 | b as u64) >> 9) as u8).collect::<Vec<u8>>();
    let size = || std::fs::metadata(&p).unwrap().len();
    { let s = RedbFacts::open(&p, &Default::default()).unwrap(); s.put_many(&(0..60).map(|b| (k(b, (b % 20 == 0) as u64), noise(b))).collect::<Vec<_>>()).unwrap(); assert_eq!(s.retain(&|k| k.extractor == 1).unwrap(), 57); }
    let before = size();
    let s = RedbFacts::open(&p, &Default::default()).unwrap();
    assert!(size() * 4 < before, "{before} -> {}", size());
    assert_eq!(s.get_many(&[k(20, 1), k(1, 0)]).unwrap(), [Some(noise(20)), None]);
}
#[test] fn facts() { let d = tempfile::tempdir().unwrap(); let p = d.path().join("f.redb"); { let s = RedbFacts::open(&p, &Default::default()).unwrap(); aperture_testkit::fact_store(&s); } assert_eq!(RedbFacts::open(&p, &Default::default()).unwrap().meta("a").unwrap(), Some(b"3".to_vec())); }
