//! Against a real server, if the environment names one; otherwise skipped,
//! saying so.
use aperture_store_api::*; use aperture_store_arcadedb::*; use aperture_testkit as t;
struct Own(Server, String);
impl Drop for Own { fn drop(&mut self) { let _ = self.0.destroy(&self.1); } }
fn own(n: &str) -> Option<Own> {
    if std::env::var("APERTURE_ARCADEDB_URL").is_err() { eprintln!("SKIPPED: set APERTURE_ARCADEDB_URL and APERTURE_ARCADEDB_PASSWORD to test against a server"); return None; }
    Some(Own(Server::from_env().unwrap(), format!("aperture_test_{}_{n}", std::process::id())))
}
#[test] fn graph() { if let Some(o) = own("g") { t::graph_store(&ArcadeGraph::open(&o.0, &o.1, true).unwrap()) } }
#[test] fn random() { if let Some(o) = own("r") { let s = ArcadeGraph::open(&o.0, &o.1, true).unwrap(); for seed in 0..4 { t::graph_store_random(&s, seed, 25) } } }
#[test] fn text() { if let Some(o) = own("t") { t::text_index(&ArcadeText::open(&o.0, &o.1, true).unwrap()) } }
#[test] fn persists_is_complete_and_raw_is_read_only() {
    let Some(o) = own("p") else { return };
    // More rows than the server returns unless asked for all.
    let nodes: Vec<_> = (0..30_000).map(|i| t::node(i, &format!("n{i}"), "p")).collect();
    let edges: Vec<_> = (0..45_000).map(|i| t::edge(i % 30_000, (i * 7) % 30_000, aperture_model::EdgeKind::ALL[(i / 30_000) as usize], "p")).collect();
    ArcadeGraph::open(&o.0, &o.1, true).unwrap().fill(&mut t::by_file(&nodes, &edges).into_iter()).unwrap();
    let s = ArcadeGraph::open(&o.0, &o.1, false).unwrap();
    assert_eq!((s.nodes(&NodeQuery::default()).unwrap().len(), s.all_edges().unwrap().len()), (30_000, 45_000));
    assert_eq!(s.raw("MATCH (n:Node) RETURN count(*) AS c").unwrap().1[0][0], 30_000);
    assert!(s.raw("MATCH (n:Node) DETACH DELETE n").is_err() && s.raw("CREATE (n:Node {id: -1})").is_err());
    assert_eq!(s.nodes(&NodeQuery::default()).unwrap().len(), 30_000);
    o.0.destroy(&o.1).unwrap();
    assert!(matches!(ArcadeGraph::open(&o.0, &o.1, false), Err(aperture_model::Error::Backend { .. })), "a lost database is damage");
    let down = Server::new("http://127.0.0.1:9", "root", "x").unwrap();
    assert!(!matches!(ArcadeGraph::open(&down, "x", false).err().unwrap(), aperture_model::Error::Backend { .. }), "an unreachable server is not");
}
