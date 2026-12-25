use aperture_store_api::*; use aperture_store_ladybug::*; use aperture_testkit as t;
#[test] fn graph() { let d = tempfile::tempdir().unwrap(); t::graph_store(&LadybugGraph::open(d.path(), &Default::default()).unwrap()) }
#[test] fn random() { let d = tempfile::tempdir().unwrap(); let s = LadybugGraph::open(d.path(), &Default::default()).unwrap(); for seed in 0..4 { t::graph_store_random(&s, seed, 25) } }
#[test] fn persists_and_raw_is_read_only() {
    let d = tempfile::tempdir().unwrap();
    { let s = LadybugGraph::open(d.path(), &Default::default()).unwrap(); s.fill(&mut t::by_file(&[t::node(1, "a", "p"), t::node(2, "b", "p")], &[t::edge(1, 2, aperture_model::EdgeKind::Calls, "p")]).into_iter()).unwrap(); }
    let s = LadybugGraph::open(d.path(), &Default::default()).unwrap();
    assert_eq!(s.all_edges().unwrap().len(), 1);
    assert_eq!(s.raw("MATCH (n:Node) RETURN count(*) AS c").unwrap().1[0][0], 2);
    assert!(s.raw("MATCH (n:Node) DETACH DELETE n").is_err());
    assert_eq!(s.nodes(&NodeQuery::default()).unwrap().len(), 2);
}
