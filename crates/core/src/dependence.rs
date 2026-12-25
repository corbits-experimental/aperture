//! What depends on what: files by all they use of each other, and files or
//! directories by their imports.

use crate::users::tenths;
use aperture_model::*;
use aperture_module_api::*;
use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

/// Which files depend on which, as node positions, with a weight that grows
/// slowly: repeated use matters less than use from many places. Two files are
/// tied by an import or by a name that one uses of the other; a call of a
/// method whose type came from elsewhere adds weight to a tie but makes none.
/// Guesses are left out, because among many files they add up to ties that do
/// not exist; so are a parent naming its child modules, which is not a
/// dependency, and what tests inside a file use.
pub(crate) fn file_links(g: &CodeGraph, tests: &Tests) -> Vec<(usize, usize, f64)> {
    let by_path: std::collections::HashMap<&str, usize> = g.files().map(|(i, n)| (n.path(), i)).collect();
    let mut inner: std::collections::HashMap<&str, Vec<Span>> = Default::default();
    for (_, n) in g.symbols().filter(|(_, n)| n.sub() == "module" && !tests.file(n.path()) && tests.symbol(n)) { inner.entry(n.path()).or_default().push(Span { start: n.start, end: n.end }); }
    let mut w: std::collections::BTreeMap<(usize, usize), (u64, bool)> = Default::default();
    for (i, n) in g.nodes() {
        let Some(a) = by_path.get(n.path()) else { continue };
        for (e, j) in g.out(i).filter(|(e, _)| e.kind.is_use() && e.confidence() > Confidence::Heuristic || e.kind == EdgeKind::Imports && e.detail().split(':').next() != Some("mod")) {
            if inner.get(e.path()).is_some_and(|v| v.iter().any(|s| s.start <= e.start && e.end <= s.end)) { continue; }
            let to = g.at(j);
            let Some(b) = by_path.get(to.path()).filter(|b| *b != a) else { continue };
            let t = w.entry((*a, *b)).or_default();
            t.0 += tenths(e.confidence());
            t.1 |= e.kind == EdgeKind::Imports || !SymbolKind::parse(to.sub()).is_some_and(|k| k.is_member());
        }
    }
    w.into_iter().filter(|x| x.1.1).map(|((a, b), (w, _))| (a, b, (w as f64 / 10.0).ln_1p())).collect()
}

/// `a/b/c.ts` at depth 2 is `a/b`; depth 0 keeps the file itself.
pub fn group(path: &str, depth: usize) -> String {
    if depth == 0 { return path.into(); }
    let dirs: Vec<&str> = path.split('/').collect();
    let n = dirs.len() - 1;
    if n == 0 { ".".into() } else { dirs[..n.min(depth)].join("/") }
}
/// Files, or directories of a depth, and the imports between them.
pub struct Links { pub nodes: Vec<String>, /// Imports from one to the other, and the ways they are written.
    pub weight: BTreeMap<(usize, usize), (u64, BTreeSet<String>)>, /// The first import of each.
    pub at: BTreeMap<(usize, usize), Location> }
/// What to look at. `path` is a directory or glob.
pub struct Which<'a> { pub path: &'a str, pub depth: usize, /// Packages too.
    pub external: bool, /// Type-only imports too.
    pub types: bool }
pub fn links(cx: &AnalysisContext, Which { path, depth, external, types }: Which) -> Result<Links> {
    let ok = cx.scope_of(path)?;
    let g = cx.graph()?;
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
    pub fn adjacency(&self) -> Adjacency {
        let mut a: Adjacency = vec![vec![]; self.nodes.len()];
        for (f, t) in self.weight.keys() { a[*f].push(*t as u32); }
        a
    }
    /// Groups ordered so that what others build on comes last.
    pub fn order(&self) -> Vec<usize> { strongly_connected(&self.adjacency()).into_iter().rev().flatten().map(|i| i as usize).collect() }
}
/// The shortest way from `s` back to itself inside `set`.
pub fn shortest(adj: &Adjacency, set: &BTreeSet<u32>, s: u32) -> Option<Vec<u32>> {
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

