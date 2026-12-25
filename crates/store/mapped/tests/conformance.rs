use aperture_store_api::GraphStore;
use aperture_store_mapped::MappedGraph;
use aperture_testkit as t;

#[test]
fn graph() {
    let d = tempfile::tempdir().unwrap();
    let s = MappedGraph::open(d.path(), &Default::default()).unwrap();
    t::graph_store(&s);
    for seed in 0..10 { t::graph_store_random(&s, seed, 25); }
}
/// What is reopened, from files and log, is what was there; a damaged log is
/// an error and not a wrong answer.
#[test]
fn reopened() {
    let d = tempfile::tempdir().unwrap();
    let open = || MappedGraph::open(d.path(), &Default::default());
    let all = |s: &MappedGraph| {
        let (mut n, mut e) = (s.nodes(&Default::default()).unwrap(), s.all_edges().unwrap());
        n.sort_by_key(|n| n.id);
        e.sort();
        (n, e)
    };
    for seed in 0..10 {
        let s = open().unwrap();
        t::graph_store_random(&s, seed, 12);
        let was = all(&s);
        drop(s);
        assert_eq!(all(&open().unwrap()), was);
    }
    let n = std::fs::read_to_string(d.path().join("CURRENT")).unwrap();
    let log = d.path().join(format!("g{n}/log"));
    let mut b = std::fs::read(&log).unwrap();
    let last = b.len() - 1;
    b[last] ^= 1;
    std::fs::write(&log, &b).unwrap();
    assert!(open().is_err());
    std::fs::write(&log, &b[..last]).unwrap();
    assert!(open().is_err());
}
