//! Which files and directories depend on which, through what.

use aperture_model::*;
use aperture_module_api::*;
use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

/// `a/b/c.ts` at depth 2 is `a/b`; depth 0 keeps the file itself.
fn group(path: &str, depth: usize) -> String {
    if depth == 0 { return path.into(); }
    let dirs: Vec<&str> = path.split('/').collect();
    let n = dirs.len() - 1;
    if n == 0 { ".".into() } else { dirs[..n.min(depth)].join("/") }
}
struct Links { nodes: Vec<String>, weight: BTreeMap<(usize, usize), (u64, BTreeSet<String>)>, at: BTreeMap<(usize, usize), Location> }
fn links(cx: &AnalysisContext, path: &str, depth: usize, external: bool) -> Result<Links> {
    let ok = cx.scope_of(path)?;
    let g = cx.graph()?;
    let types = !cx.params.0.contains_key("type_only") || cx.params.bool("type_only");
    let mut names = BTreeSet::new();
    let label = |n: &Node<'_>| if n.kind == NodeKind::Package { n.qname().to_string() } else { group(n.path(), depth) };
    for (_, n) in g.files().filter(|(_, n)| ok(n) && !n.lang().is_empty()) { names.insert(label(&n)); }
    let mut raw = vec![];
    for e in g.edges().filter(|e| e.kind == EdgeKind::Imports) {
        let (a, b) = (g.node(e.src()).unwrap(), g.node(e.dst()).unwrap());
        let mech = e.detail().split(':').next().unwrap_or("").to_string();
        if !ok(&a) || b.kind == NodeKind::Package && !external || b.kind == NodeKind::File && !ok(&b) || !types && mech == "type-only" { continue; }
        names.insert(label(&b));
        raw.push((label(&a), label(&b), mech, Location { id: Some(a.id), path: a.path().to_string(), line: e.line }));
    }
    let nodes: Vec<String> = names.into_iter().collect();
    let ix: BTreeMap<&str, usize> = nodes.iter().enumerate().map(|(i, n)| (n.as_str(), i)).collect();
    let (mut weight, mut at): (BTreeMap<_, (u64, BTreeSet<String>)>, BTreeMap<_, Location>) = Default::default();
    for (a, b, m, l) in raw {
        let k = (ix[a.as_str()], ix[b.as_str()]);
        if k.0 == k.1 { continue; }
        let e = weight.entry(k).or_default();
        e.0 += 1;
        e.1.insert(m);
        // The first one, in whatever order the edges come.
        match at.entry(k) { Entry::Vacant(e) => { e.insert(l); } Entry::Occupied(mut e) => if (&l.path, l.line) < (&e.get().path, e.get().line) { e.insert(l); } }
    }
    Ok(Links { nodes, weight, at })
}
impl Links {
    fn adjacency(&self) -> Adjacency {
        let mut a: Adjacency = vec![vec![]; self.nodes.len()];
        for (f, t) in self.weight.keys() { a[*f].push(*t as u32); }
        a
    }
    /// Groups ordered so that what others build on comes last.
    fn order(&self) -> Vec<usize> { strongly_connected(&self.adjacency()).into_iter().rev().flatten().map(|i| i as usize).collect() }
}
fn common(m: Manifest) -> Manifest {
    m.param("depth", "directory depth to group by; 0 keeps files", 2u64).param("path", "directory or glob", "").param("type_only", "count type-only imports", true)
}

pub struct Dependencies;
impl Analysis for Dependencies {
    fn manifest(&self) -> Manifest {
        common(Manifest::new("dependencies", "How do directories depend on each other, and on which packages?"))
            .param("view", "graph, matrix or packages", "graph").param("external", "include packages in the graph", false).param("limit", "most connected groups to keep", 60u64)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let view = cx.params.str("view");
        if view == "packages" {
            let ok = cx.scope()?;
            let g = cx.graph()?;
            let items = g.nodes().filter(|(_, n)| n.kind == NodeKind::Package).filter_map(|(i, n)| {
                let from: BTreeSet<&str> = g.inc(i).filter(|e| e.0.kind == EdgeKind::Imports && ok(&g.at(e.1))).map(|e| g.at(e.1).path()).collect();
                (!from.is_empty()).then(|| rank(&n, from.len() as f64, [("used_by", serde_json::json!(from.iter().take(5).collect::<Vec<_>>()))]))
            });
            return Ok(Report::ranking("Packages by importing files", "files", items, cx.params.usize("limit")));
        }
        if !matches!(view, "graph" | "matrix") { return Err(Error::invalid(format!("view `{view}`; use graph, matrix or packages"))); }
        let l = links(cx, cx.params.str("path"), cx.params.usize("depth"), cx.params.bool("external") && view == "graph")?;
        let mut degree = vec![0u64; l.nodes.len()];
        for ((a, b), w) in &l.weight { degree[*a] += w.0; degree[*b] += w.0; }
        let mut top: Vec<usize> = (0..l.nodes.len()).collect();
        top.sort_by_key(|i| (std::cmp::Reverse(degree[*i]), *i));
        top.truncate(cx.params.usize("limit"));
        let keep: BTreeSet<usize> = top.into_iter().collect();
        let order: Vec<usize> = l.order().into_iter().filter(|i| keep.contains(i)).collect();
        let mut r = if view == "matrix" {
            let values = order.iter().map(|a| order.iter().map(|b| l.weight.get(&(*a, *b)).map_or(0.0, |w| w.0 as f64)).collect()).collect();
            let names: Vec<String> = order.iter().map(|i| l.nodes[*i].clone()).collect();
            Report::new("Dependency matrix", Shape::Matrix { rows: names.clone(), columns: names, values }).note("A row imports from a column. Rows are ordered from the top layer down, so entries below the diagonal are cycles.")
        } else {
            Report::new("Dependencies", Shape::Graph {
                vertices: order.iter().map(|i| GraphVertex { id: l.nodes[*i].clone(), label: l.nodes[*i].clone(), group: None }).collect(),
                links: l.weight.iter().filter(|(k, _)| keep.contains(&k.0) && keep.contains(&k.1)).map(|(k, w)| GraphLink { from: l.nodes[k.0].clone(), to: l.nodes[k.1].clone(), label: w.1.iter().cloned().collect::<Vec<_>>().join(", "), weight: w.0 as f64 }).collect(),
            })
        };
        r.omitted = (l.nodes.len() - keep.len()) as u64;
        Ok(r)
    }
}

const STARTS: Limit = Limit::new("cycle_starts", 50, "Members of a dependency cycle from which its shortest loop is looked for.").within(1, 1_000_000);
pub const LIMITS: &[&Limit] = &[&STARTS];
pub struct Cycles;
impl Analysis for Cycles {
    fn manifest(&self) -> Manifest {
        let mut m = common(Manifest::new("cycles", "Which files or directories import each other in a circle, and which import closes it?")).part_of("problems");
        m.params[0].default = 0u64.into();
        m
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        // On the whole project: a circle that also runs through other
        // directories is one of this directory too.
        let depth = cx.params.usize("depth");
        let l = links(cx, "", depth, false)?;
        let (ok, g) = (cx.scope()?, cx.graph()?);
        let mine: BTreeSet<String> = g.files().filter(|(_, n)| ok(n)).map(|(_, n)| group(n.path(), depth)).collect();
        let mine = |i: &u32| mine.contains(&l.nodes[*i as usize]);
        let adj = l.adjacency();
        let mut items = Vec::new();
        for c in strongly_connected(&adj).into_iter().filter(|c| c.len() > 1 && c.iter().any(mine)) {
            let set: BTreeSet<u32> = c.iter().copied().collect();
            // The shortest loop through one of them is the clearest example.
            let path = c.iter().filter(|i| mine(i)).take(cx.limit(&STARTS)).filter_map(|s| shortest(&adj, &set, *s)).min_by_key(|p| p.len()).unwrap_or_default();
            let names: Vec<&str> = path.iter().chain(path.first()).map(|i| l.nodes[*i as usize].as_str()).collect();
            let at = path.first().zip(path.get(1)).and_then(|(a, b)| l.at.get(&(*a as usize, *b as usize))).cloned().unwrap_or_default();
            let id = format!("{:016x}", stable_hash(c.iter().map(|i| l.nodes[*i as usize].as_str()).collect::<Vec<_>>().join("\n").as_bytes()));
            let trail = path.iter().zip(path.iter().skip(1).chain(path.first())).filter_map(|(a, b)| Some(Step { at: l.at.get(&(*a as usize, *b as usize))?.clone(), says: format!("{} depends on {}", l.nodes[*a as usize], l.nodes[*b as usize]) })).collect();
            items.push(Finding { trail, ..Finding::new("dependency-cycle", Severity::Warning, at, format!("{} members depend on each other; shortest loop: {}", c.len(), names.join(" → ")), id) });
        }
        items.sort_by(|a, b| a.at.path.cmp(&b.at.path).then(a.message.cmp(&b.message)));
        Ok(Report::new("Dependency cycles", Shape::Findings { items }))
    }
}
fn shortest(adj: &Adjacency, set: &BTreeSet<u32>, s: u32) -> Option<Vec<u32>> {
    let mut prev: BTreeMap<u32, u32> = BTreeMap::new();
    let mut q = std::collections::VecDeque::from([s]);
    while let Some(x) = q.pop_front() {
        for y in adj[x as usize].iter().filter(|y| set.contains(y)) {
            if *y == s { let mut p = vec![x]; let mut c = x; while c != s { c = prev[&c]; p.push(c); } p.reverse(); return Some(p); }
            if *y != s && !prev.contains_key(y) { prev.insert(*y, x); q.push_back(*y); }
        }
    }
    None
}

pub struct Coupling;
impl Analysis for Coupling {
    fn manifest(&self) -> Manifest { common(Manifest::new("coupling", "Which modules are most depended on, and which are most fragile?")).param("limit", "rows", 40u64) }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let l = links(cx, cx.params.str("path"), cx.params.usize("depth"), false)?;
        let mut n = vec![(0u64, 0u64); l.nodes.len()];
        for (a, b) in l.weight.keys() { n[*a].1 += 1; n[*b].0 += 1; }
        let mut rows: Vec<(u64, Vec<serde_json::Value>)> = l.nodes.iter().zip(&n).map(|(m, (i, o))| {
            let inst = if i + o == 0 { 0.0 } else { *o as f64 / (i + o) as f64 };
            (i + o, vec![m.clone().into(), (*i).into(), (*o).into(), ((inst * 100.0).round() / 100.0).into()])
        }).collect();
        rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1[0].as_str().cmp(&b.1[0].as_str())));
        let omitted = rows.len().saturating_sub(cx.params.usize("limit")) as u64;
        rows.truncate(cx.params.usize("limit"));
        let mut r = Report::new("Coupling", Shape::Table { columns: ["module", "used by", "uses", "instability"].map(String::from).to_vec(), rows: rows.into_iter().map(|r| r.1).collect() }).note("instability = uses ÷ (uses + used by). Stable modules (near 0) should not depend on unstable ones (near 1).");
        r.omitted = omitted;
        Ok(r)
    }
}
