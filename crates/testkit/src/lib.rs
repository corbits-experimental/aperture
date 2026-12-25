//! One conformance suite per storage port. An adapter is done when it passes.

use aperture_model::*;
use aperture_store_api::*;
use rustc_hash::FxHashSet;
use std::collections::{BTreeMap, BTreeSet};

/// Deterministic random numbers, so a failure can be replayed from its seed.
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        mix(self.0)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

pub fn node(id: u64, name: &str, path: &str) -> NodeRow {
    NodeRow {
        id: NodeId(id), kind: NodeKind::Symbol, sub: "function".into(), name: name.into(),
        qname: format!("m.{name}"), path: path.into(), lang: "rust".into(), attrs: "{}".into(),
        start: 1, end: 9, line: 2, end_line: 3, views: 1, ast_hash: u64::MAX - id, ..Default::default()
    }
}
pub fn edge(src: u64, dst: u64, kind: EdgeKind, path: &str) -> EdgeRow {
    EdgeRow {
        src: NodeId(src), dst: NodeId(dst), kind, path: path.into(), start: src as u32 & 0xffff, end: 7, line: 3,
        view: ViewId::Syntax, confidence: Confidence::Scoped, best: true, detail: String::new(),
    }
}
/// Rows as [`GraphStore::fill`] takes them, one file at a time.
pub fn by_file(nodes: &[NodeRow], edges: &[EdgeRow]) -> Vec<Batch> {
    let mut files: BTreeMap<String, FileRows> = BTreeMap::new();
    for n in nodes { files.entry(n.path.clone()).or_default().nodes.push(n.clone()); }
    for e in edges { files.entry(e.path.to_string()).or_default().edges.push(e.clone()); }
    files.into_iter().map(|(path, f)| std::sync::Arc::new(vec![FileRows { path, ..f }])).collect()
}
fn sorted_nodes(mut v: Vec<NodeRow>) -> Vec<NodeRow> {
    v.sort_by_key(|n| n.id);
    v
}
fn sorted(mut v: Vec<EdgeRow>) -> Vec<EdgeRow> {
    v.sort();
    v
}

pub fn graph_store(s: &dyn GraphStore) {
    use EdgeKind::*;
    s.clear().unwrap();
    assert!(s.nodes(&NodeQuery::default()).unwrap().is_empty());
    s.fill(&mut std::iter::empty()).unwrap();

    // Hostile text and ids above i64::MAX survive unchanged.
    let nasty = "quote \" ' back\\slash, comma\nnewline\t{json: [1]} $x {{y}} é 漢字 🦀 -- /* */ \u{1}";
    let mut a = node(1, nasty, "src/a b'c.rs");
    a.text = nasty.repeat(50);
    a.signature = "fn a<'a>(x: &'a str) -> Vec<\"q\">".into();
    a.attrs = r#"{"k":"v \" w"}"#.into();
    let big = node(u64::MAX - 5, "big", "b.rs");
    let nodes = vec![a.clone(), node(2, "two", "b.rs"), big.clone(), node(4, "two", "c.rs")];
    let mut heur = edge(1, 2, Calls, &a.path);
    heur.best = false;
    heur.detail = nasty.into();
    let edges = vec![
        heur.clone(), edge(1, u64::MAX - 5, Calls, &a.path), edge(2, 4, Imports, "b.rs"),
        edge(4, 4, Calls, "c.rs"), edge(2, 999, Calls, "b.rs"),
    ];
    s.fill(&mut by_file(&nodes, &edges).into_iter()).unwrap();
    assert_eq!(sorted_nodes(s.nodes(&NodeQuery::default()).unwrap()), sorted_nodes(nodes.clone()), "round trip");
    let real = sorted(edges[..4].to_vec());
    assert_eq!(sorted(s.all_edges().unwrap()), real, "dangling edge is ignored, the rest round-trip");

    // Queries.
    let q = |q: NodeQuery| sorted_nodes(s.nodes(&q).unwrap()).into_iter().map(|n| n.id.0).collect::<Vec<_>>();
    assert_eq!(q(NodeQuery { ids: Some(vec![NodeId(2), NodeId(2), NodeId(77), big.id]), ..Default::default() }), [2, big.id.0]);
    assert_eq!(q(NodeQuery { ids: Some(vec![]), ..Default::default() }), [0u64; 0]);
    // Long lists, with repeats.
    assert_eq!(q(NodeQuery { ids: Some((0..12_000).map(|i| NodeId(i % 7_000)).collect()), ..Default::default() }), [1, 2, 4]);
    assert_eq!(q(NodeQuery { paths: Some((0..900).map(|i| if i % 300 == 0 { "b.rs".into() } else { format!("none{i}") }).collect()), ..Default::default() }), [2, big.id.0]);
    assert_eq!(q(NodeQuery { name: Some("two".into()), ..Default::default() }), [2, 4]);
    let part = nodes.iter().filter(|n| n.qname.to_ascii_lowercase().contains("wo")).map(|n| n.id.0).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(q(NodeQuery { contains: Some("wo".into()), ..Default::default() }).into_iter().collect::<std::collections::BTreeSet<_>>(), part);
    assert_eq!(q(NodeQuery { name: Some(nasty.into()), ..Default::default() }), [1]);
    assert_eq!(q(NodeQuery { paths: Some(vec![a.path.clone(), "zz".into()]), ..Default::default() }), [1]);
    assert_eq!(q(NodeQuery { name: Some("two".into()), paths: Some(vec!["c.rs".into()]), ..Default::default() }), [4]);
    assert_eq!(q(NodeQuery { kind: Some(NodeKind::File), ..Default::default() }), [0u64; 0]);
    assert_eq!(s.nodes(&NodeQuery { limit: Some(2), ..Default::default() }).unwrap().len(), 2);
    let e = |of: &[u64], direction, kinds: &[EdgeKind], best_only| {
        sorted(s.edges(&EdgeQuery { of: of.iter().map(|i| NodeId(*i)).collect(), direction, kinds: kinds.into(), best_only }).unwrap())
    };
    assert_eq!(e(&[1], Direction::Out, &[Calls], false).len(), 2);
    assert_eq!(e(&[1], Direction::Out, &[Calls], true).len(), 1);
    assert_eq!(e(&[4], Direction::In, &[], true).len(), 2);
    assert_eq!(e(&[4, 4], Direction::In, &[Imports], true).len(), 1);
    assert!(e(&[], Direction::In, &[], false).is_empty());
    assert_eq!(s.edges_of_file("b.rs").unwrap(), [edge(2, 4, Imports, "b.rs")]);

    // A file can own an edge between nodes of other files.
    let foreign = edge(4, 1, Implements, "b.rs");
    s.apply(&GraphDelta { add_edges: vec![foreign.clone()], ..Default::default() }).unwrap();
    assert_eq!(sorted(s.edges_of_file("b.rs").unwrap()), sorted(vec![edge(2, 4, Imports, "b.rs"), foreign]));

    // Updating a node keeps edges that point at it.
    let mut two = node(2, "renamed", "b.rs");
    two.line = 50;
    let d = GraphDelta { upsert_nodes: vec![two.clone(), node(6, "six", "b.rs")], replace_edges_of: vec!["b.rs".into()], add_edges: vec![edge(6, 2, Calls, "b.rs")], ..Default::default() };
    s.apply(&d).unwrap();
    let after = (sorted_nodes(s.nodes(&NodeQuery::default()).unwrap()), sorted(s.all_edges().unwrap()));
    assert_eq!(after.0.len(), 5);
    assert!(after.1.contains(&heur) && after.1.contains(&edge(6, 2, Calls, "b.rs")) && !after.1.iter().any(|e| e.kind == Imports || e.kind == Implements));
    s.apply(&d).unwrap();
    assert_eq!((sorted_nodes(s.nodes(&NodeQuery::default()).unwrap()), sorted(s.all_edges().unwrap())), after, "apply is idempotent");
    // Removing a node removes its edges in both directions.
    s.apply(&GraphDelta { remove_nodes: vec![NodeId(2), NodeId(12345)], ..Default::default() }).unwrap();
    assert!(s.all_edges().unwrap().iter().all(|e| e.src.0 != 2 && e.dst.0 != 2));
    s.clear().unwrap();
    assert!(s.nodes(&NodeQuery::default()).unwrap().is_empty() && s.all_edges().unwrap().is_empty());
}

/// Random deltas must leave `s` equal to a plain map model.
pub fn graph_store_random(s: &dyn GraphStore, seed: u64, steps: usize) {
    let mut r = Rng(seed);
    let (mut nodes, mut edges): (BTreeMap<NodeId, NodeRow>, BTreeSet<EdgeRow>) = Default::default();
    s.clear().unwrap();
    for step in 0..steps {
        let mut d = GraphDelta::default();
        for _ in 0..r.below(3) { d.remove_nodes.push(NodeId(r.below(30) as u64)); }
        let mut seen = FxHashSet::default();
        for _ in 0..r.below(6) {
            let id = r.below(30) as u64;
            if seen.insert(id) && !d.remove_nodes.contains(&NodeId(id)) {
                d.upsert_nodes.push(node(id, &format!("n{}", r.below(9)), &format!("f{}", id % 5)));
            }
        }
        for _ in 0..r.below(3) {
            let p = format!("f{}", r.below(5));
            if !d.replace_edges_of.contains(&p) { d.replace_edges_of.push(p); }
        }
        for p in d.replace_edges_of.clone() {
            for _ in 0..r.below(8) {
                // The source may be elsewhere: `impl Trait for TypeOfAnotherFile`.
                let e = edge(r.below(30) as u64, r.below(30) as u64, EdgeKind::ALL[r.below(EdgeKind::ALL.len())], &p);
                if !d.add_edges.contains(&e) { d.add_edges.push(e); }
            }
        }
        edges.retain(|e| !d.replace_edges_of.iter().any(|p| **p == *e.path) && !d.remove_nodes.contains(&e.src) && !d.remove_nodes.contains(&e.dst));
        d.remove_nodes.iter().for_each(|i| { nodes.remove(i); });
        d.upsert_nodes.iter().for_each(|n| { nodes.insert(n.id, n.clone()); });
        edges.extend(d.add_edges.iter().filter(|e| nodes.contains_key(&e.src) && nodes.contains_key(&e.dst)).cloned());
        s.apply(&d).unwrap();
        assert_eq!(sorted_nodes(s.nodes(&NodeQuery::default()).unwrap()), nodes.values().cloned().collect::<Vec<_>>(), "seed {seed} step {step}");
        assert_eq!(sorted(s.all_edges().unwrap()), edges.iter().cloned().collect::<Vec<_>>(), "seed {seed} step {step}");
    }
}

pub fn text_index(t: &dyn TextIndex) {
    let doc = |id, kind, name: &str, body: &str| TextDoc { id: NodeId(id), kind, path: "p".into(), name: name.into(), body: body.into() };
    use NodeKind::*;
    t.clear().unwrap();
    assert!(t.search("x", &[], 5).unwrap().is_empty());
    t.update(&[], &[
        doc(1, Symbol, "parseHTTPConfig", "reads the file"), doc(2, Symbol, "sha256_digest", "hash bytes"),
        doc(3, Symbol, "sha512_digest", "hash bytes"), doc(4, Comment, "", "TODO parse the http config lazily"),
        doc(u64::MAX, Symbol, "größeÄndern", "resize"),
    ]).unwrap();
    let ids = |q: &str, k: &[NodeKind]| t.search(q, k, 10).unwrap().into_iter().map(|h| h.id.0).collect::<Vec<_>>();
    assert_eq!(ids("http config", &[])[0], 1, "names outrank prose");
    assert_eq!(ids("http config", &[Comment]), [4]);
    assert_eq!(ids("sha256", &[]), [2], "digits distinguish names");
    assert_eq!(ids("ÄNDERN", &[]), [u64::MAX]);
    assert_eq!(ids("parsehttpconfig", &[]), [1]);
    assert!(ids("", &[]).is_empty() && ids("\"(+-*:~^", &[]).is_empty() && ids("nothing_like_this", &[]).is_empty());
    assert!(ids("name:sha256 AND (", &[]).contains(&2), "query syntax is just text");
    assert!(t.search("sha256", &[], 0).unwrap().is_empty());
    t.update(&[NodeId(2)], &[doc(1, Symbol, "renamed", "now different")]).unwrap();
    assert!(ids("sha256", &[]).is_empty());
    assert_eq!(ids("renamed", &[]), [1]);
    assert_eq!(ids("parseHTTPConfig", &[Symbol]), [0u64; 0], "old text is gone");
    t.update(&[], &[doc(7, Symbol, &"x".repeat(100_000), "long")]).unwrap();
    assert_eq!(ids("long", &[]), [7]);
}

pub fn fact_store(f: &dyn FactStore) {
    let k = |b: u8, e| FactKey { blob: BlobId([b; 20]), extractor: e };
    assert_eq!(f.get_many(&[k(1, 1)]).unwrap(), [None]);
    f.put_many(&[(k(2, 1), vec![]), (k(1, 1), vec![7; 100_000]), (k(1, u64::MAX), b"x".to_vec())]).unwrap();
    assert_eq!(f.get_many(&[k(1, u64::MAX), k(9, 9), k(1, 1), k(2, 1)]).unwrap(), [Some(b"x".to_vec()), None, Some(vec![7; 100_000]), Some(vec![])]);
    f.put_many(&[(k(1, 1), b"new".to_vec())]).unwrap();
    assert_eq!(f.get_many(&[k(1, 1)]).unwrap(), [Some(b"new".to_vec())]);
    assert_eq!(f.meta("a").unwrap(), None);
    f.set_meta(&[("a", b"1"), ("b", b"2")]).unwrap();
    f.set_meta(&[("a", b"3")]).unwrap();
    assert_eq!((f.meta("a").unwrap(), f.meta("b").unwrap()), (Some(b"3".to_vec()), Some(b"2".to_vec())));
    assert_eq!(f.retain(&|x| x.extractor == 1).unwrap(), 1);
    assert_eq!(f.get_many(&[k(1, u64::MAX), k(2, 1)]).unwrap(), [None, Some(vec![])]);
}

pub fn metric_store(m: &dyn MetricStore) {
    let p = |metric: &str, series: &str, time, value| MetricPoint { metric: metric.into(), series: series.into(), time, value };
    m.clear().unwrap();
    assert!(m.series("none", "x").unwrap().is_empty() && m.scan("none", 0, 9).unwrap().is_empty());
    let odd = "src/a b,\"c\"=d.ts#größe'";
    // Out of order, with a repeat inside the batch.
    m.write(&[p("cc", "a", 5, 5.0), p("cc", "a", 1, 1.0), p("cc", "b", 3, -0.5), p("cc", odd, 0, 1e9), p("loc", "a", 1, 9.0), p("cc", "a", 5, 6.0)]).unwrap();
    assert_eq!(m.series("cc", "a").unwrap(), [(1, 1.0), (5, 6.0)]);
    assert_eq!(m.series("cc", odd).unwrap(), [(0, 1e9)]);
    // Backfill earlier history, and replace an existing point.
    m.write(&[p("cc", "a", -3, 0.25), p("cc", "a", 1, 2.0)]).unwrap();
    assert_eq!(m.series("cc", "a").unwrap(), [(-3, 0.25), (1, 2.0), (5, 6.0)]);
    m.write(&[p("cc", "a", 1, 1.0)]).unwrap();
    assert_eq!(m.series("cc", "a").unwrap()[1], (1, 1.0), "rewriting an old value wins again");
    let mut s = m.scan("cc", 1, 5).unwrap();
    s.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(s, [("a".to_string(), vec![(1, 1.0)]), ("b".to_string(), vec![(3, -0.5)])], "range is half-open");
    assert!(m.scan("cc", 5, 5).unwrap().is_empty());
    m.clear().unwrap();
    assert!(m.series("cc", "a").unwrap().is_empty());
    m.write(&[p("cc", "a", 1, 4.0)]).unwrap();
    assert_eq!(m.series("cc", "a").unwrap(), [(1, 4.0)], "usable after clear");
}

pub fn annotation_log(l: &dyn AnnotationLog) {
    let a = |id: &str, body: &str| Annotation {
        id: id.into(), kind: "purpose".into(), body: body.into(), author: "agent".into(), created: 1, data: None,
        target: Target::Symbol { id: NodeId(u64::MAX), path: "a.rs".into(), qname: "x.y".into(), kind: "function".into() }, target_hash: u64::MAX,
    };
    assert!(l.load().unwrap().is_empty());
    l.append(&AnnotationEntry::Put(a("1", "multi\nline \"quoted\" 🦀"))).unwrap();
    l.append(&AnnotationEntry::Put(a("2", "b"))).unwrap();
    l.append(&AnnotationEntry::Put(a("2", "edited"))).unwrap();
    assert_eq!(l.load().unwrap(), [a("1", "multi\nline \"quoted\" 🦀"), a("2", "edited")]);
    l.append(&AnnotationEntry::Remove { id: "1".into() }).unwrap();
    assert_eq!(l.load().unwrap(), [a("2", "edited")]);
}
