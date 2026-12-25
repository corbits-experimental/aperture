use aperture_store_api::*; use aperture_store_files::*;
#[test] fn annotations() { let d = tempfile::tempdir().unwrap(); aperture_testkit::annotation_log(&FileAnnotations::new(d.path().join("x/a.jsonl"))) }
#[test] fn survives_torn_and_conflicted_lines() {
    let d = tempfile::tempdir().unwrap(); let p = d.path().join("a.jsonl"); let l = FileAnnotations::new(&p);
    aperture_testkit::annotation_log(&l);
    let mut s = std::fs::read_to_string(&p).unwrap(); s += "<<<<<<< HEAD\n{\"op\":\"put\",\"id\":\"tor"; std::fs::write(&p, s).unwrap();
    assert_eq!(l.load().unwrap().len(), 1);
    let mut a = l.load().unwrap().remove(0); a.id = "9".into(); l.append(&AnnotationEntry::Put(a)).unwrap();
    assert_eq!(l.load().unwrap().len(), 2, "a new entry does not join the torn line");
}
