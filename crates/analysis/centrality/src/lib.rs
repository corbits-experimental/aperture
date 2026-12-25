//! What the rest of the code rests on.

use aperture_model::*;
use aperture_core::{Abilities, tenths, trust};
use aperture_module_api::*;
use rustc_hash::{FxHashMap, FxHashSet};

/// Weighted PageRank. Mass of nodes without outgoing links is spread evenly.
pub fn pagerank(n: usize, edges: &[(u32, u32, f64)], damping: f64) -> Vec<f64> { pagerank_from(edges, damping, &vec![1.0 / n.max(1) as f64; n]) }
/// The same, seen from some nodes: `start` says where walks begin, and sums
/// to one.
pub fn pagerank_from(edges: &[(u32, u32, f64)], damping: f64, start: &[f64]) -> Vec<f64> {
    let n = start.len();
    let mut out = vec![0.0; n];
    for (a, _, w) in edges { out[*a as usize] += w; }
    let mut r = start.to_vec();
    for _ in 0..100 {
        let loose: f64 = (0..n).filter(|i| out[*i] == 0.0).map(|i| r[i]).sum();
        let mut next: Vec<f64> = start.iter().map(|s| s * (1.0 - damping + damping * loose)).collect();
        for (a, b, w) in edges { next[*b as usize] += damping * r[*a as usize] * w / out[*a as usize]; }
        let delta: f64 = r.iter().zip(&next).map(|(a, b)| (a - b).abs()).sum();
        r = next;
        if delta < 1e-9 { break; }
    }
    r
}

pub struct Centrality;
impl Analysis for Centrality {
    fn manifest(&self) -> Manifest {
        Manifest::new("centrality", "Which symbols or files does the rest of the code rest on? (PageRank)")
            .param("level", "symbols or files", "symbols").param("path", "directory or glob", "").param("limit", "rows", 30u64).param("damping", "0 to 1", 0.85)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (g, ok) = (cx.graph()?, cx.scope()?);
        let d = cx.params.f64("damping");
        if !(0.0..1.0).contains(&d) { return Err(Error::invalid("damping must be at least 0 and below 1")); }
        let files = match cx.params.str("level") { "files" => true, "symbols" => false, l => return Err(Error::invalid(format!("level `{l}`; use symbols or files"))) };
        let ids: Vec<usize> = g.nodes().filter(|(_, n)| if files { n.kind == NodeKind::File && !n.lang().is_empty() } else { n.kind == NodeKind::Symbol && n.sub() != "impl" }).map(|x| x.0).collect();
        let ix: FxHashMap<usize, u32> = ids.iter().enumerate().map(|(i, x)| (*x, i as u32)).collect();
        let by_path: FxHashMap<&str, usize> = g.files().map(|(i, n)| (n.path(), i)).collect();
        let mut edges: Vec<(u32, u32, f64)> = vec![];
        for (i, _) in g.nodes() {
            for (e, j) in g.out(i).filter(|e| e.0.kind.is_use() || files && e.0.kind == EdgeKind::Imports) {
                let (a, b) = if files { let f = |k: usize| by_path.get(g.at(k).path()).copied(); match (f(i), f(j)) { (Some(a), Some(b)) => (a, b), _ => continue } } else { (i, j) };
                if a != b && let (Some(a), Some(b)) = (ix.get(&a), ix.get(&b)) { edges.push((*a, *b, trust(e.confidence()))); }
            }
        }
        // Repeated use matters less than use from many places.
        edges.sort_by_key(|e| (e.0, e.1));
        edges.dedup_by(|e, first| (e.0, e.1) == (first.0, first.1) && { first.2 += e.2; true });
        for e in &mut edges { e.2 = e.2.ln_1p(); }
        let r = pagerank(ids.len(), &edges, d);
        let mut users = vec![0u64; ids.len()];
        for e in &edges { users[e.1 as usize] += 1; }
        let n = ids.len() as f64;
        let items = ids.iter().enumerate().filter(|(_, x)| ok(&g.at(**x))).map(|(i, x)| { let node = &g.at(*x); rank(node, thousandths(r[i] * n), [("kind", node.sub().to_string().into()), ("users", users[i].into())]) });
        Ok(Report::ranking(if files { "Central files" } else { "Central symbols" }, "score", items, cx.params.usize("limit")).note("1.0 is average. The whole project is ranked before the path filter applies."))
    }
}

pub struct Map;
impl Analysis for Map {
    fn manifest(&self) -> Manifest {
        Manifest::new("map", "The most important definitions of the project, or around some code, within a budget of tokens")
            .param("budget", "about how many tokens the answer may take", 2000u64).param("focus", "what you work on: files, directories, symbol names or ids, separated by commas", "").param("path", "directory or glob", "")
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (g, ok) = (cx.graph()?, cx.scope()?);
        let mut ids: Vec<usize> = g.symbols().filter(|(_, n)| !matches!(n.sub(), "impl" | "module") && n.name() != "_").map(|x| x.0).collect();
        // By id: positions in the graph depend on the order of edits.
        ids.sort_by_key(|i| g.at(*i).id);
        let ix: FxHashMap<usize, u32> = ids.iter().enumerate().map(|(i, x)| (*x, i as u32)).collect();
        let focus: Vec<&str> = cx.params.str("focus").split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
        let mut w: FxHashMap<(u32, u32), u64> = FxHashMap::default();
        // What only tests lean on is not what the project rests on.
        for i in ids.iter().filter(|i| !focus.is_empty() || !cx.tests.symbol(&g.at(**i))) {
            for (e, j) in g.out(*i).filter(|e| e.0.kind.is_use()) {
                let (Some(a), Some(b)) = (ix.get(i), ix.get(&j)) else { continue };
                if a == b { continue; }
                *w.entry((*a, *b)).or_default() += tenths(e.confidence()) * 10;
                // Around a piece of code, who uses it matters too.
                if !focus.is_empty() { *w.entry((*b, *a)).or_default() += tenths(e.confidence()) * 3; }
            }
        }
        let mut edges: Vec<(u32, u32, f64)> = w.into_iter().map(|((a, b), w)| (a, b, (w as f64 / 100.0).ln_1p())).collect();
        edges.sort_by_key(|e| (e.0, e.1));
        let mut start = vec![0.0; ids.len()];
        for t in &focus {
            let id = NodeId::from_hex(t);
            let inside = format!("{}/", t.trim_end_matches('/'));
            let hit: Vec<usize> = ids.iter().enumerate().filter(|(_, x)| { let n = &g.at(**x); Some(n.id) == id || n.path() == *t || n.path().starts_with(&inside) || n.qname() == *t || n.name() == *t }).map(|x| x.0).collect();
            if hit.is_empty() { return Err(Error::not_found(format!("focus `{t}`"))); }
            for h in &hit { start[*h] += 1.0 / hit.len() as f64 / focus.len() as f64; }
        }
        if focus.is_empty() { start.fill(1.0 / ids.len().max(1) as f64); }
        let r = pagerank_from(&edges, 0.85, &start);
        let mut order: Vec<usize> = (0..ids.len()).filter(|i| { let n = &g.at(ids[*i]); ok(n) && !n.signature().is_empty() && (start[*i] > 0.0 && !focus.is_empty() || !cx.tests.symbol(n)) }).collect();
        order.sort_by(|a, b| r[*b].total_cmp(&r[*a]).then_with(|| g.at(ids[*a]).id.cmp(&g.at(ids[*b]).id)));
        // Three characters of code are about one token; every line also has its
        // frame and place.
        let cost = |s: &str| s.chars().count() / 3 + 5;
        let (mut left, mut files, mut shown) = (cx.params.usize("budget"), std::collections::BTreeMap::<&str, Vec<usize>>::new(), 0);
        for i in &order {
            let n = &g.at(ids[*i]);
            let need = cost(&label(n)) + if files.contains_key(n.path()) { 0 } else { cost(n.path()) };
            if need > left { break; }
            left -= need;
            shown += 1;
            files.entry(n.path()).or_default().push(*i);
        }
        let mut files: Vec<(&str, f64, Vec<usize>)> = files.into_iter().map(|(p, mut v)| { v.sort_by_key(|i| g.at(ids[*i]).start); (p, v.iter().map(|i| r[*i]).sum(), v) }).collect();
        files.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
        let children = files.into_iter().map(|(p, s, v)| TreeNode { label: p.into(), size: s, color: 0.0, at: Some(Location { id: None, path: p.into(), line: 0 }), children: v.into_iter().map(|i| { let n = &g.at(ids[i]); TreeNode { label: label(n), size: r[i], color: 0.0, at: Some(location(n)), children: vec![] } }).collect() }).collect();
        let mut out = Report::new("Map", Shape::Tree { root: TreeNode { label: ".".into(), size: 1.0, color: 0.0, at: None, children } });
        out.omitted = (order.len() - shown) as u64;
        Ok(out)
    }
}
/// A signature on one line, with the type it belongs to, cut if very long.
fn label(n: &Node<'_>) -> String {
    let s = n.signature().split_whitespace().collect::<Vec<_>>().join(" ");
    let s = match n.qname().rsplit_once('.') { Some((o, _)) if !o.is_empty() => format!("[{o}] {s}"), _ => s };
    if s.chars().count() > 200 { s.chars().take(199).chain(['…']).collect() } else { s }
}

pub struct CallCount;
impl Analysis for CallCount {
    fn manifest(&self) -> Manifest {
        Manifest::new("call-count", "Which functions are called from the most places in the source? (static call sites)")
            .param("direction", "in (called by) or out (calls)", "in").param("view", "ranking or histogram", "ranking").param("path", "directory or glob", "").param("limit", "rows", 30u64)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (g, ok, u) = (cx.graph()?, cx.scope()?, cx.uses()?);
        let inn = match cx.params.str("direction") { "in" => true, "out" => false, d => return Err(Error::invalid(format!("direction `{d}`; use in or out"))) };
        let items: Vec<RankItem> = g.symbols().filter(|(_, n)| ok(n) && SymbolKind::parse(n.sub()).is_some_and(|k| k.is_callable())).map(|(i, n)| {
            let es: Vec<(Edge<'_>, usize)> = if inn { g.inc(i).collect() } else { g.out(i).collect() };
            let mut es: Vec<_> = es.into_iter().filter(|e| e.0.kind == EdgeKind::Calls).collect();
            // Calls of a supertype's method may run this one.
            let near = es.len();
            if inn { es.extend(u.dispatched(i)); }
            let sites: FxHashSet<(&str, u32)> = es.iter().map(|e| (e.0.path(), e.0.start)).collect();
            let others: FxHashSet<usize> = es.iter().map(|e| e.1).collect();
            let sure = es[..near].iter().filter(|e| e.0.confidence() > Confidence::Heuristic).map(|e| (e.0.path(), e.0.start)).collect::<FxHashSet<_>>().len();
            rank(&n, sites.len() as f64, [(if inn { "callers" } else { "callees" }, others.len().into()), ("guessed", (sites.len() - sure).into())])
        }).collect();
        match cx.params.str("view") {
            "ranking" => Ok(Report::ranking("Functions by call sites", "call sites", items, cx.params.usize("limit"))),
            "histogram" => Ok(Report::histogram("Functions by call sites", "call sites", &items.iter().map(|i| i.value).collect::<Vec<_>>())),
            v => Err(Error::invalid(format!("view `{v}`; use ranking or histogram"))),
        }
    }
}

pub struct Impact;
impl Analysis for Impact {
    fn manifest(&self) -> Manifest {
        Manifest::new("impact", "What could break if this symbol or file changes?").param("target", "symbol id, or file path", "").param("depth", "steps to follow", 5u64).param("limit", "rows", 100u64)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let g = cx.graph()?;
        let u = cx.uses()?;
        let t = cx.params.str("target");
        let start: Vec<usize> = match NodeId::from_hex(t).and_then(|i| g.idx(i)) { Some(i) => vec![i], None => g.nodes().filter(|(_, n)| n.path() == t && matches!(n.kind, NodeKind::File | NodeKind::Symbol)).map(|x| x.0).collect() };
        if start.is_empty() { return Err(Error::not_found(format!("impact target `{t}`"))); }
        let mut dist: FxHashMap<usize, (u32, f64)> = start.iter().map(|i| (*i, (0, 1.0))).collect();
        let mut level = start.clone();
        for d in 1..=cx.params.usize("depth") as u32 {
            let mut next = vec![];
            for i in level {
                let p = dist[&i].1;
                for (j, sure) in u.of(i) {
                    let q = p * sure;
                    match dist.get_mut(&j) { None => { dist.insert(j, (d, q)); next.push(j) } Some(x) if x.0 == d && x.1 < q => x.1 = q, _ => {} }
                }
            }
            next.sort_unstable();
            level = next;
        }
        let items: Vec<RankItem> = dist.into_iter().filter(|(_, d)| d.0 > 0).map(|(i, (d, p))| { let n = &g.at(i); rank(n, thousandths(p / d as f64), [("distance", d.into()), ("kind", if n.sub().is_empty() { "file".into() } else { n.sub().to_string().into() })]) }).collect();
        let files = items.iter().map(|i| &i.at.path).collect::<FxHashSet<_>>().len();
        let note = format!("{} dependents in {files} files.", items.len());
        Ok(Report::ranking("Impact", "likelihood", items, cx.params.usize("limit")).note(note))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn known_ranks() {
        // Two nodes in a loop share rank; a node both point at gets more.
        let r = pagerank(2, &[(0, 1, 1.0), (1, 0, 1.0)], 0.85);
        assert!((r[0] - 0.5).abs() < 1e-9);
        let r = pagerank(3, &[(0, 2, 1.0), (1, 2, 1.0)], 0.85);
        assert!((r.iter().sum::<f64>() - 1.0).abs() < 1e-9);
        // Solved by hand: x = 0.05 + 0.85 h/3, h = x + 1.7x.
        let x = 0.05 / (1.0 - 0.85 * 2.7 / 3.0);
        assert!((r[0] - x).abs() < 1e-7 && (r[2] - 2.7 * x).abs() < 1e-7, "{r:?}");
        assert!(pagerank(0, &[], 0.85).is_empty());
    }
}
