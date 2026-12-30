//! What depends on what. There is one list of ties between files, made of
//! their imports and of all they use of each other; whoever asks says which
//! kinds of ties count, and gets the number of those that did not.

use crate::users::tenths;
use aperture_model::*;
use aperture_module_api::*;
use rustc_hash::FxHashMap;
use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

/// Why one file is tied to another: the strongest reason there is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// An import, or a use of something that needs none (`crate::a::run()`).
    Plain,
    /// Only for types, which are gone when the program runs.
    Types,
    /// Files of one package that see each other without an import, as in Go.
    Mates,
    /// A module names one that stands inside it, as `mod x;` does.
    Nested,
    /// Only what tests inside the file use.
    Tests,
}
/// A file and what it is tied to, as positions in the graph.
pub struct Tie {
    pub from: u32, /// A file, or a package.
    pub to: u32,
    pub kind: Kind,
    /// Imports that count for this kind, and how they are written.
    pub imports: u32, pub ways: BTreeSet<Box<str>>,
    /// The line of the first import, or else of the first use.
    pub line: u32,
    /// Grows slowly: repeated use matters less than use from many places.
    pub weight: f64,
}
/// Where tests stand in files that are none.
pub(crate) struct InnerTests<'a>(FxHashMap<&'a str, Vec<Span>>);
impl<'a> InnerTests<'a> {
    pub fn new(g: &'a CodeGraph, tests: &Tests) -> Self {
        let mut m: FxHashMap<&str, Vec<Span>> = Default::default();
        for (_, n) in g.symbols().filter(|(_, n)| !tests.file(n.path()) && tests.symbol(n)) { m.entry(n.path()).or_default().push(Span { start: n.start, end: n.end }); }
        InnerTests(m)
    }
    pub fn has(&self, path: &str, start: u32, end: u32) -> bool { self.0.get(path).is_some_and(|v| v.iter().any(|s| s.start <= start && end <= s.end)) }
}
#[derive(Default)]
struct Draft { /// Imports of each kind, the ways they are written, and the first line.
    by: BTreeMap<Kind, (u32, BTreeSet<Box<str>>, u32)>, tenths: u64, used: Option<(Kind, u32)> }

/// A use whose target was guessed makes no tie, because among many files such
/// guesses add up to ties that do not exist. A call of a method whose type
/// came from elsewhere adds weight to a tie, but makes none.
pub(crate) fn ties(g: &CodeGraph, tests: &Tests, files: &dyn FactsView) -> Vec<Tie> {
    let by_path: FxHashMap<&str, usize> = g.files().map(|(i, n)| (n.path(), i)).collect();
    let inner = InnerTests::new(g, tests);
    let rules: FxHashMap<&str, &Semantics> = g.files().map(|(_, n)| n.lang()).collect::<BTreeSet<_>>().into_iter().map(|l| (l, files.semantics(l))).collect();
    let dir = |p: &str| p.rsplit_once('/').map_or(0, |x| x.0.len());
    let mut all: BTreeMap<(u32, u32), Draft> = Default::default();
    for (i, n) in g.nodes() {
        let Some(&a) = by_path.get(n.path()) else { continue };
        for (e, j) in g.out(i).filter(|(e, _)| e.kind.is_use() && e.confidence() > Confidence::Heuristic || e.kind == EdgeKind::Imports) {
            // An implementation may be written in a third file. The type
            // remains the source of the symbol edge, while the dependency
            // and its line number belong to the implementing file.
            let a = if e.kind == EdgeKind::Implements {
                by_path.get(e.path()).copied().unwrap_or(a)
            } else { a };
            let to = g.at(j);
            let b = if to.kind == NodeKind::Package { j } else { match by_path.get(to.path()) { Some(b) if *b != a => *b, _ => continue } };
            let test = inner.has(e.path(), e.start, e.end);
            let t = all.entry((a as u32, b as u32)).or_default();
            if e.kind == EdgeKind::Imports {
                let detail = e.detail();
                let way = detail.split(':').next().unwrap_or("");
                let kind = if test { Kind::Tests } else { match way { "type-only" => Kind::Types, "mod" => Kind::Nested, _ => Kind::Plain } };
                let x = t.by.entry(kind).or_insert((0, BTreeSet::new(), e.line));
                x.0 += 1;
                x.2 = x.2.min(e.line);
                if !x.1.contains(way) { x.1.insert(way.into()); }
                if matches!(kind, Kind::Plain | Kind::Types) { t.tenths += tenths(e.confidence()); }
                continue;
            }
            if !test { t.tenths += tenths(e.confidence()); }
            let of = SymbolKind::parse(to.sub());
            if of.is_some_and(|k| k.is_member()) { continue; }
            let owner = g.at(a);
            let how = rules.get(owner.lang()).copied().unwrap_or(&Semantics::DEFAULT);
            let kind = if test { Kind::Tests }
                else if how.types_vanish && (e.kind == EdgeKind::HasType || matches!(of, Some(SymbolKind::Interface | SymbolKind::TypeAlias))) { Kind::Types }
                else if how.shared && dir(owner.path()) == dir(to.path()) && owner.path()[..dir(owner.path())] == to.path()[..dir(to.path())] { Kind::Mates }
                else { Kind::Plain };
            let first = (kind, e.line);
            t.used = Some(t.used.map_or(first, |u| u.min(first)));
        }
    }
    all.into_iter().filter_map(|((from, to), t)| {
        let weight = (t.tenths as f64 / 10.0).ln_1p();
        // What a type-only import brings stays type-only. A module that uses
        // what stands inside it depends on that, besides naming it.
        let used = t.used.filter(|u| !(u.0 < Kind::Types && t.by.contains_key(&Kind::Types)));
        let imported = t.by.into_iter().next();
        let (kind, (imports, ways, line)) = match (imported, used) {
            (Some((k, _)), Some((u, line))) if u < k => (u, (0, [UNWRITTEN.into()].into(), line)),
            (Some(x), _) => x,
            (None, Some((u, line))) => (u, (0, [UNWRITTEN.into()].into(), line)),
            // Members alone.
            (None, None) => return None,
        };
        Some(Tie { from, to, kind, imports, ways, line, weight })
    }).collect()
}
/// How a tie without an import is called, where imports say how they are made.
pub const UNWRITTEN: &str = "by name";

/// Which files depend on which, as node positions, with a weight. A parent
/// naming its child modules is not a dependency, and what tests inside a file
/// use is not one of the file.
pub(crate) fn file_links(g: &CodeGraph, ties: &[Tie]) -> Vec<(usize, usize, f64)> {
    ties.iter().filter(|t| t.kind <= Kind::Mates && g.at(t.to as usize).kind == NodeKind::File).map(|t| (t.from as usize, t.to as usize, t.weight)).collect()
}

/// `a/b/c.ts` at depth 2 is `a/b`; depth 0 keeps the file itself.
pub fn group(path: &str, depth: usize) -> String {
    if depth == 0 { return path.into(); }
    let dirs: Vec<&str> = path.split('/').collect();
    let n = dirs.len() - 1;
    if n == 0 { ".".into() } else { dirs[..n.min(depth)].join("/") }
}
/// Files, or directories of a depth, and what ties them.
pub struct Links { pub nodes: Vec<String>, /// Imports from one to the other, at least one, and the ways they are written.
    pub weight: BTreeMap<(usize, usize), (u64, BTreeSet<Box<str>>)>, /// The first import of each.
    pub at: BTreeMap<(usize, usize), Location>,
    /// Pairs that would be tied too if these kinds counted.
    pub left: BTreeMap<Kind, usize> }
/// What to look at. `path` is a directory or glob.
#[derive(Clone, Copy, Default)]
pub struct Which<'a> { pub path: &'a str, pub depth: usize, /// Packages too.
    pub external: bool, /// Ties by types alone too.
    pub types: bool, /// Files of tests, and what tests inside a file use.
    pub tests: bool, /// A module that names those inside it, and the files of one package.
    pub nested: bool, /// As if these did not depend on each other, files or groups by name.
    pub without: &'a [(String, String)], /// As if these files or directories stood in that group.
    pub moved: &'a [(String, String)] }
impl Which<'_> {
    fn moves(&self, path: &str) -> Option<&(String, String)> { self.moved.iter().find(|m| path.strip_prefix(m.0.as_str()).is_some_and(|r| r.is_empty() || r.starts_with('/'))) }
    /// The group that a file is in, after what is moved.
    pub fn group(&self, path: &str) -> String { self.moves(path).map_or_else(|| group(path, self.depth), |m| group(&format!("{}/", m.1), self.depth)) }
    fn takes(&self, k: Kind) -> bool { match k { Kind::Plain => true, Kind::Types => self.types, Kind::Mates | Kind::Nested => self.nested, Kind::Tests => self.tests } }
}
/// Parameters for tools that let their user choose; [`chosen`] reads them.
pub fn params(m: Manifest) -> Manifest {
    m.param("type_only", "count imports of types alone", true).param("tests", "count test code too", false)
        .param("nested", "count a module that names one inside it (`mod x;`), and files of one package that see each other without an import", false)
}
pub fn chosen<'a>(p: &Params, path: &'a str, depth: usize) -> Which<'a> { Which { path, depth, external: false, types: p.bool("type_only"), tests: p.bool("tests"), nested: p.bool("nested"), ..Default::default() } }
/// `a -> b, c -> d`
pub fn arrows(text: &str) -> Result<Vec<(String, String)>> {
    text.split(',').map(str::trim).filter(|s| !s.is_empty()).map(|s| match s.split_once("->").map(|(a, b)| (a.trim(), b.trim())) {
        Some((a, b)) if !a.is_empty() && !b.is_empty() => Ok((a.trim_end_matches('/').to_string(), b.trim_end_matches('/').to_string())),
        _ => Err(Error::invalid(format!("`{s}`; write it as `a -> b`, and several with commas between"))),
    }).collect()
}

pub fn links(cx: &AnalysisContext, which: Which) -> Result<Links> {
    use crate::Abilities;
    let ok = cx.scope_of(which.path)?;
    let (g, ties) = (cx.graph()?, cx.ties()?);
    let label = |n: &Node<'_>| if n.kind == NodeKind::Package { n.qname().to_string() } else { which.group(n.path()) };
    if let Some(m) = which.moved.iter().find(|m| !g.files().any(|(_, n)| (Which { moved: std::slice::from_ref(*m), ..which }).moves(n.path()).is_some())) { return Err(Error::not_found(format!("file or directory `{}` to move", m.0))); }
    let mut gone = vec![false; which.without.len()];
    let mut names: BTreeSet<String> = g.files().filter(|(_, n)| ok(n) && !n.lang().is_empty() && (which.tests || !cx.tests.file(n.path()))).map(|(_, n)| label(&n)).collect();
    let (mut raw, mut left) = (vec![], vec![]);
    for t in ties.iter() {
        let (a, b) = (g.at(t.from as usize), g.at(t.to as usize));
        if !ok(&a) || b.kind == NodeKind::Package && !which.external || b.kind == NodeKind::File && !ok(&b) { continue; }
        let kind = if cx.tests.file(a.path()) || b.kind == NodeKind::File && cx.tests.file(b.path()) { Kind::Tests } else { t.kind };
        let (from, to) = (label(&a), label(&b));
        if from == to { continue; }
        if let Some(i) = which.without.iter().position(|(x, y)| (x == a.path() && y == b.path()) || (*x == from && *y == to)) { gone[i] = true; continue; }
        // Files of one package that a move takes apart need an import.
        let apart = |k: Kind| k == Kind::Mates && (which.moves(a.path()).is_some() || which.moves(b.path()).is_some());
        // Types count or not also in the code of tests.
        if [kind, t.kind].iter().any(|k| !which.takes(*k) && !apart(*k)) { left.push((kind.max(t.kind), from, to)); continue; }
        names.insert(from.clone());
        names.insert(to.clone());
        raw.push((from, to, t, Location { id: Some(a.id), path: a.path().to_string(), line: t.line }));
    }
    if let Some(i) = gone.iter().position(|x| !x) { return Err(Error::not_found(format!("dependency `{} -> {}` to leave out", which.without[i].0, which.without[i].1))); }
    let nodes: Vec<String> = names.into_iter().collect();
    let ix: BTreeMap<&str, usize> = nodes.iter().enumerate().map(|(i, n)| (n.as_str(), i)).collect();
    let (mut weight, mut at): (BTreeMap<_, (u64, BTreeSet<Box<str>>)>, BTreeMap<_, Location>) = Default::default();
    for (a, b, t, l) in raw {
        let k = (ix[a.as_str()], ix[b.as_str()]);
        let e = weight.entry(k).or_default();
        e.0 += t.imports.max(1) as u64;
        e.1.extend(t.ways.iter().cloned());
        match at.entry(k) { Entry::Vacant(e) => { e.insert(l); } Entry::Occupied(mut e) => if (&l.path, l.line) < (&e.get().path, e.get().line) { e.insert(l); } }
    }
    let there = |a: &str, b: &str| ix.get(a).zip(ix.get(b)).is_some_and(|(a, b)| weight.contains_key(&(*a, *b)));
    left.sort_unstable();
    left.dedup();
    let mut n: BTreeMap<Kind, usize> = BTreeMap::new();
    for (k, a, b) in left { if !there(&a, &b) { *n.entry(k).or_default() += 1; } }
    Ok(Links { nodes, weight, at, left: n })
}
impl Links {
    pub fn adjacency(&self) -> Adjacency {
        let mut a: Adjacency = vec![vec![]; self.nodes.len()];
        for (f, t) in self.weight.keys() { a[*f].push(*t as u32); }
        a
    }
    /// Groups ordered so that what others build on comes last.
    pub fn order(&self) -> Vec<usize> { strongly_connected(&self.adjacency()).into_iter().rev().flatten().map(|i| i as usize).collect() }
    /// What did not count, and how it would.
    pub fn left_out(&self) -> Option<String> {
        let v: Vec<String> = self.left.iter().map(|(k, n)| match k {
            Kind::Plain => unreachable!("always counts"),
            Kind::Types => format!("{n} by types alone (type_only=true)"),
            Kind::Mates => format!("{n} between files of one package that need no import (nested=true)"),
            Kind::Nested => format!("{n} from a module to one inside it (nested=true)"),
            Kind::Tests => format!("{n} by test code (tests=true)"),
        }).collect();
        (!v.is_empty()).then(|| format!("Links left out: {}.", v.join(", ")))
    }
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

