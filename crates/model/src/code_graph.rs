//! The graph as algorithms and questions see it: a [`Sheet`] and, over it,
//! what was edited since. Copying one is cheap; copies share the sheet.
//!
//! Nodes are known by their position, below [`CodeGraph::len`]. A position
//! stays the same while the graph is edited; one whose node is gone stays
//! empty, and has no links.

use crate::sheet::{Cold, Hot, InMemory, Link, NONE, Place, Sheet, Writer};
use crate::{Confidence, EdgeKind, EdgeRow, FileRows, GraphDelta, NodeId, NodeKind, NodeRow, Result, ViewId};
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::Arc;

#[derive(Clone)]
pub struct CodeGraph { base: Arc<Sheet>, over: Over }

/// Edits since the sheet was written.
#[derive(Clone, Default)]
struct Over {
    any: bool,
    /// Nodes of the sheet that are gone, or say something else now.
    gone: FxHashSet<u32>,
    now: FxHashMap<u32, Arc<NodeRow>>,
    /// Nodes behind those of the sheet, and where they are.
    more: Vec<Option<Arc<NodeRow>>>,
    ids: FxHashMap<NodeId, u32>,
    /// All nodes of the files that differ, in order.
    files: FxHashMap<Arc<str>, Vec<u32>>,
    /// Files whose links in the sheet no longer hold.
    unlinked: FxHashSet<u32>,
    links: Vec<Option<(u32, u32, Arc<EdgeRow>)>>,
    out: FxHashMap<u32, Vec<u32>>,
    inc: FxHashMap<u32, Vec<u32>>,
    by_file: FxHashMap<Arc<str>, Vec<u32>>,
}

/// A node, wherever it is kept.
#[derive(Clone, Copy)]
pub struct Node<'a> {
    pub id: NodeId,
    pub kind: NodeKind,
    pub start: u32,
    pub end: u32,
    pub line: u32,
    pub end_line: u32,
    pub exported: bool,
    /// Nothing but where it stands keeps it from other packages.
    pub public: bool,
    from: Kept<'a>,
}
#[derive(Clone, Copy)]
enum Kept<'a> { Sheet(&'a Sheet, &'a Hot, u32), Row(&'a NodeRow) }
impl<'a> Kept<'a> {
    #[inline]
    fn cold(sheet: &'a Sheet, at: u32) -> &'a Cold { &sheet.cold[at as usize] }
}
macro_rules! say {
    ($($(#[$doc:meta])* $name:ident: $ty:ty = |$s:ident, $h:ident, $c:ident| $sheet:expr, |$r:ident| $row:expr;)*) => {
        impl<'a> Node<'a> { $($(#[$doc])* #[inline] pub fn $name(&self) -> $ty { match self.from { Kept::Sheet($s, $h, at) => { let $c = move || Kept::cold($s, at); let _ = (&$c, $h); $sheet } Kept::Row($r) => $row } })* }
    };
}
say! {
    /// Symbol kind, comment placement, or package manager.
    sub: &'a str = |s, h, c| s.word(h.sub), |r| &r.sub;
    lang: &'a str = |s, h, c| s.word(h.lang), |r| &r.lang;
    name: &'a str = |s, h, c| s.str(h.name), |r| &r.name;
    /// File this node was derived from; empty for packages.
    path: &'a str = |s, h, c| s.path(h.file), |r| &r.path;
    qname: &'a str = |s, h, c| s.str(c().qname), |r| &r.qname;
    signature: &'a str = |s, h, c| s.str(c().signature), |r| &r.signature;
    /// Comment text, or documentation.
    text: &'a str = |s, h, c| s.str(c().text), |r| &r.text;
    /// JSON object: metrics, aliases and module attributes.
    attrs: &'a str = |s, h, c| s.str(c().attrs), |r| &r.attrs;
    name_start: u32 = |s, h, c| c().name_start, |r| r.name_start;
    name_end: u32 = |s, h, c| c().name_end, |r| r.name_end;
    ast_hash: u64 = |s, h, c| c().ast_hash, |r| r.ast_hash;
    shape_hash: u64 = |s, h, c| c().shape_hash, |r| r.shape_hash;
    views: u32 = |s, h, c| c().views, |r| r.views;
}
impl Node<'_> {
    pub fn row(&self) -> NodeRow {
        if let Kept::Row(r) = self.from { return r.clone(); }
        NodeRow {
            id: self.id, kind: self.kind, sub: self.sub().into(), name: self.name().into(), qname: self.qname().into(), path: self.path().into(), lang: self.lang().into(), signature: self.signature().into(),
            text: self.text().into(), start: self.start, end: self.end, name_start: self.name_start(), name_end: self.name_end(), line: self.line, end_line: self.end_line, exported: self.exported, public: self.public,
            ast_hash: self.ast_hash(), shape_hash: self.shape_hash(), views: self.views(), attrs: self.attrs().into(),
        }
    }
    pub fn seen_by(&self, v: ViewId) -> bool { self.views() & (1 << v as u32) != 0 }
}
impl std::fmt::Debug for Node<'_> { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { self.row().fmt(f) } }
impl<'a> From<&'a NodeRow> for Node<'a> {
    #[inline]
    fn from(r: &'a NodeRow) -> Self { Node { id: r.id, kind: r.kind, start: r.start, end: r.end, line: r.line, end_line: r.end_line, exported: r.exported, public: r.public, from: Kept::Row(r) } }
}

/// A link between two nodes, by position.
#[derive(Clone, Copy)]
pub struct Edge<'a> {
    pub from: usize,
    pub to: usize,
    pub kind: EdgeKind,
    pub start: u32,
    pub end: u32,
    pub line: u32,
    number: u32,
    of: Tie<'a>,
    graph: &'a CodeGraph,
}
#[derive(Clone, Copy)]
enum Tie<'a> { Sheet(&'a Link), Row(&'a EdgeRow) }
impl<'a> Edge<'a> {
    pub fn src(&self) -> NodeId { self.graph.at(self.from).id }
    pub fn dst(&self) -> NodeId { self.graph.at(self.to).id }
    /// File whose text produced this edge.
    pub fn path(&self) -> &'a str { match self.of { Tie::Sheet(l) => self.graph.base.path(l.file), Tie::Row(r) => &r.path } }
    /// Import mechanism and names, for example `type-only:Foo,Bar`.
    pub fn detail(&self) -> &'a str { match self.of { Tie::Sheet(l) => self.graph.base.detail(l), Tie::Row(r) => &r.detail } }
    #[inline]
    pub fn view(&self) -> ViewId { match self.of { Tie::Sheet(l) => l.view(), Tie::Row(r) => r.view } }
    #[inline]
    pub fn confidence(&self) -> Confidence { match self.of { Tie::Sheet(l) => l.confidence(), Tie::Row(r) => r.confidence } }
    #[inline]
    pub fn best(&self) -> bool { match self.of { Tie::Sheet(l) => l.best != 0, Tie::Row(r) => r.best } }
    /// See [`CodeGraph::edge`].
    pub fn number(&self) -> u32 { self.number }
    pub fn row(&self) -> EdgeRow {
        if let Tie::Row(r) = self.of { return r.clone(); }
        EdgeRow { src: self.src(), dst: self.dst(), kind: self.kind, path: self.path().into(), start: self.start, end: self.end, line: self.line, view: self.view(), confidence: self.confidence(), best: self.best(), detail: self.detail().into() }
    }
}
impl std::fmt::Debug for Edge<'_> { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { self.row().fmt(f) } }

impl Default for CodeGraph { fn default() -> Self { CodeGraph::new(vec![], vec![]) } }
impl From<Sheet> for CodeGraph { fn from(s: Sheet) -> Self { CodeGraph { base: Arc::new(s), over: Over::default() } } }
impl CodeGraph {
    /// A graph in memory. Of nodes with the same id the first counts; links
    /// without both ends are left out.
    pub fn new(mut nodes: Vec<NodeRow>, edges: Vec<EdgeRow>) -> Self {
        let mut seen = FxHashSet::default();
        nodes.retain(|n| seen.insert(n.id));
        nodes.sort_by(|a, b| a.path.cmp(&b.path));
        let write = || -> Result<Sheet> {
            let mut w = Writer::new(&InMemory)?;
            for f in nodes.chunk_by(|a, b| a.path == b.path) { w.file(&f[0].path, &f.iter().collect::<Vec<_>>(), &[])?; }
            let mut links: Vec<&EdgeRow> = edges.iter().collect();
            links.sort_unstable();
            links.dedup();
            for l in links.chunk_by(|a, b| a.path == b.path) { w.file(&l[0].path, &[], l)?; }
            w.finish()
        };
        write().expect("memory takes every row").into()
    }
    /// Positions are below this; some may be empty.
    pub fn len(&self) -> usize { self.base.len() + self.over.more.len() }
    pub fn is_empty(&self) -> bool { self.nodes().next().is_none() }
    /// Is there a node at this position?
    #[inline]
    pub fn is(&self, i: usize) -> bool {
        if !self.over.any { return i < self.base.len(); }
        match i.checked_sub(self.base.len()) { Some(j) => self.over.more.get(j).is_some_and(|n| n.is_some()), None => !self.over.gone.contains(&(i as u32)) }
    }
    /// The node at a position. Do not ask for one that is not there.
    #[inline]
    pub fn at(&self, i: usize) -> Node<'_> {
        if self.over.any && let Some(r) = self.edited(i) { return r.into(); }
        let (s, h) = (&*self.base, &self.base.hot[i]);
        Node { id: NodeId(h.id), kind: NodeKind::from_code(h.kind), start: h.start, end: h.end, line: h.line, end_line: h.end_line, exported: h.shown & 1 != 0, public: h.shown & 2 != 0, from: Kept::Sheet(s, h, i as u32) }
    }
    fn edited(&self, i: usize) -> Option<&NodeRow> {
        match i.checked_sub(self.base.len()) { Some(j) => self.over.more[j].as_deref(), None => self.over.now.get(&(i as u32)).map(|n| &**n) }
    }
    pub fn nodes(&self) -> impl Iterator<Item = (usize, Node<'_>)> + '_ { (0..self.len()).filter(|i| self.is(*i)).map(|i| (i, self.at(i))) }
    pub fn par_nodes(&self) -> impl ParallelIterator<Item = (usize, Node<'_>)> + '_ { (0..self.len()).into_par_iter().filter(|i| self.is(*i)).map(|i| (i, self.at(i))) }
    pub fn idx(&self, id: NodeId) -> Option<usize> {
        if self.over.any && let Some(i) = self.over.ids.get(&id) { return Some(*i as usize); }
        self.base.find(id).filter(|i| !self.over.gone.contains(i)).map(|i| i as usize)
    }
    pub fn node(&self, id: NodeId) -> Option<Node<'_>> { self.idx(id).map(|i| self.at(i)) }
    /// The nodes of one file, in the order they are written.
    pub fn in_file(&self, path: &str) -> impl Iterator<Item = (usize, Node<'_>)> + '_ {
        let other = self.over.files.get(path);
        let own = if other.is_some() { 0..0 } else { self.base.file(path).map_or(0..0, |f| self.base.within(f)) };
        own.chain(other.into_iter().flatten().copied()).map(|i| (i as usize, self.at(i as usize)))
    }
    /// Every node of that name, in no order.
    pub fn named(&self, name: &str) -> impl Iterator<Item = (usize, Node<'_>)> + '_ {
        let o = &self.over;
        let name2 = name.to_string();
        self.base.named(name).filter(|i| !o.gone.contains(i) && !o.now.contains_key(i))
            .chain(o.now.iter().filter(move |(_, n)| n.name == name2).map(|(i, _)| *i))
            .chain(o.more.iter().enumerate().filter({ let name = name.to_string(); move |(_, n)| n.as_ref().is_some_and(|n| n.name == name) }).map(|(j, _)| (self.base.len() + j) as u32))
            .map(|i| (i as usize, self.at(i as usize)))
    }
    pub fn files(&self) -> impl Iterator<Item = (usize, Node<'_>)> { self.nodes().filter(|(_, n)| n.kind == NodeKind::File) }
    pub fn symbols(&self) -> impl Iterator<Item = (usize, Node<'_>)> { self.nodes().filter(|(_, n)| n.kind == NodeKind::Symbol) }

    #[inline]
    fn tied<'a>(&'a self, l: &'a Link) -> Edge<'a> {
        let number = ((l as *const Link as usize - self.base.links.as_ptr() as usize) / size_of::<Link>()) as u32;
        Edge { number, from: l.src as usize, to: l.dst as usize, kind: l.kind(), start: l.start, end: l.end, line: l.line, of: Tie::Sheet(l), graph: self }
    }
    /// The link of a number, which holds until the graph is edited.
    pub fn edge(&self, number: u32) -> Edge<'_> {
        match self.base.links.get(number as usize) { Some(l) => self.tied(l), None => self.added(number - self.base.links.len() as u32).expect("a link that is there") }
    }
    fn added(&self, i: u32) -> Option<Edge<'_>> {
        let (from, to, r) = self.over.links.get(i as usize)?.as_ref()?;
        Some(Edge { number: self.base.links.len() as u32 + i, from: *from as usize, to: *to as usize, kind: r.kind, start: r.start, end: r.end, line: r.line, of: Tie::Row(r), graph: self })
    }
    #[inline]
    fn holds(&self, l: &Link) -> bool { !self.over.any || !self.over.unlinked.contains(&l.file) && !self.over.gone.contains(&l.src) && !self.over.gone.contains(&l.dst) }
    /// Links that leave a node, the best ones or all.
    pub fn leaving(&self, i: usize, best: bool) -> impl Iterator<Item = Edge<'_>> + '_ {
        let more = if self.over.any { self.over.out.get(&(i as u32)) } else { None };
        self.base.from(i, best).iter().filter(|l| self.holds(l)).map(|l| self.tied(l)).chain(more.into_iter().flatten().filter_map(|e| self.added(*e)).filter(move |e| !best || e.best()))
    }
    /// Links that lead to a node, the best ones or all.
    pub fn reaching(&self, i: usize, best: bool) -> impl Iterator<Item = Edge<'_>> + '_ {
        let more = if self.over.any { self.over.inc.get(&(i as u32)) } else { None };
        self.base.onto(i, best).iter().map(|e| &self.base.links[*e as usize]).filter(|l| self.holds(l)).map(|l| self.tied(l)).chain(more.into_iter().flatten().filter_map(|e| self.added(*e)).filter(move |e| !best || e.best()))
    }
    /// Outgoing best links as `(link, destination)`.
    pub fn out(&self, i: usize) -> impl Iterator<Item = (Edge<'_>, usize)> + '_ { self.leaving(i, true).map(|e| (e, e.to)) }
    /// Incoming best links as `(link, source)`.
    pub fn inc(&self, i: usize) -> impl Iterator<Item = (Edge<'_>, usize)> + '_ { self.reaching(i, true).map(|e| (e, e.from)) }
    /// Every best link.
    pub fn edges(&self) -> impl Iterator<Item = Edge<'_>> + '_ { self.all_edges().filter(|e| e.best()) }
    pub fn all_edges(&self) -> impl Iterator<Item = Edge<'_>> + '_ {
        self.base.links.iter().filter(|l| self.holds(l)).map(|l| self.tied(l)).chain((0..self.over.links.len() as u32).filter_map(|i| self.added(i)))
    }
    /// Every link written in a file.
    pub fn written_in(&self, path: &str) -> impl Iterator<Item = Edge<'_>> + '_ {
        self.base.file(path).into_iter().flat_map(|f| self.base.links_of(f)).filter(|l| self.holds(l)).map(|l| self.tied(l))
            .chain(self.over.by_file.get(path).into_iter().flatten().filter_map(|e| self.added(*e)))
    }

    /// Rows that are not in the sheet. With many, [`CodeGraph::write`] pays.
    pub fn loose(&self) -> usize { let o = &self.over; o.gone.len() + o.now.len() + o.more.len() + o.links.len() + o.unlinked.len() }
    /// Rows of the sheet.
    pub fn settled(&self) -> usize { self.base.len() + self.base.links.len() }
    /// How many best links there are, roughly while the graph is edited.
    pub fn links(&self) -> usize { if self.over.any { self.edges().count() } else { self.base.best() } }
    /// Every row there is now, file by file, a part at a time.
    pub fn batches(&self) -> impl Iterator<Item = Arc<Vec<FileRows>>> + '_ {
        let mut paths: Vec<&str> = self.base.paths().chain(self.over.files.keys().map(|p| &**p)).chain(self.over.by_file.keys().map(|p| &**p)).collect();
        paths.sort_unstable();
        paths.dedup();
        let mut from = 0;
        std::iter::from_fn(move || {
            let part = &paths[from..(from + 1_024).min(paths.len())];
            from += part.len();
            (!part.is_empty()).then(|| Arc::new(part.par_iter().map(|p| FileRows { path: p.to_string(), nodes: self.in_file(p).map(|n| n.1.row()).collect(), edges: self.written_in(p).map(|e| e.row()).collect() }).collect()))
        })
    }
    /// Write everything anew, without what is gone.
    pub fn write(&self, place: &dyn Place) -> Result<Sheet> { Sheet::write(place, &mut self.batches()) }

    fn unlink(&mut self, e: u32) {
        let Some((a, b, r)) = self.over.links[e as usize].take() else { return };
        for (m, k) in [(&mut self.over.out, a), (&mut self.over.inc, b)] { if let Some(v) = m.get_mut(&k) { v.retain(|x| *x != e); } }
        if let Some(v) = self.over.by_file.get_mut(&r.path) { v.retain(|x| *x != e); }
    }
    /// The list of a file's nodes, to be changed.
    fn listing(&mut self, path: &str) -> &mut Vec<u32> {
        if !self.over.files.contains_key(path) {
            let now: Vec<u32> = self.in_file(path).map(|n| n.0 as u32).filter(|i| !self.over.gone.contains(i)).collect();
            self.over.files.insert(path.into(), now);
        }
        self.over.files.get_mut(path).expect("just put there")
    }
    /// Bring the graph to the state a store reaches by applying `d`. The cost
    /// depends on the change, not on the size of the graph.
    pub fn apply(&mut self, d: &GraphDelta) {
        self.over.any = true;
        let n = self.base.len() as u32;
        for p in &d.replace_edges_of {
            if let Some(f) = self.base.file(p) { self.over.unlinked.insert(f); }
            for e in self.over.by_file.remove(p.as_str()).unwrap_or_default() { self.unlink(e); }
        }
        for id in &d.remove_nodes {
            let Some(i) = self.idx(*id) else { continue };
            let path = self.at(i).path().to_string();
            let i = i as u32;
            self.listing(&path).retain(|x| *x != i);
            let ties: Vec<u32> = [self.over.out.remove(&i), self.over.inc.remove(&i)].into_iter().flatten().flatten().collect();
            for e in ties { self.unlink(e); }
            self.over.ids.remove(id);
            if i < n { self.over.gone.insert(i); self.over.now.remove(&i); } else { self.over.more[(i - n) as usize] = None; }
        }
        let mut touched: std::collections::BTreeSet<&str> = Default::default();
        for r in &d.upsert_nodes {
            touched.insert(&r.path);
            let i = match self.idx(r.id) {
                Some(i) => {
                    let was = self.at(i).path();
                    if was != r.path { let was = was.to_string(); self.listing(&was).retain(|x| *x != i as u32); self.listing(&r.path).push(i as u32); } else { self.listing(&r.path); }
                    i as u32
                }
                None => {
                    let i = n + self.over.more.len() as u32;
                    self.listing(&r.path).push(i);
                    self.over.more.push(None);
                    self.over.ids.insert(r.id, i);
                    i
                }
            };
            let r = Arc::new(r.clone());
            if i < n { self.over.now.insert(i, r); } else { self.over.more[(i - n) as usize] = Some(r); }
        }
        for p in touched {
            let mut v = std::mem::take(self.listing(p));
            v.sort_unstable_by_key(|i| { let n = self.at(*i as usize); (n.start, n.end, n.id) });
            *self.listing(p) = v;
        }
        let mut new: Vec<&EdgeRow> = d.add_edges.iter().collect();
        new.sort_unstable();
        new.dedup();
        for e in new {
            let (Some(a), Some(b)) = (self.idx(e.src), self.idx(e.dst)) else { continue };
            // Written twice, it is there once.
            let same = |x: Edge<'_>| x.to == b && x.kind == e.kind && x.start == e.start && x.end == e.end && x.path() == &*e.path && x.row() == *e;
            if self.leaving(a, false).any(same) { continue; }
            let i = self.over.links.len() as u32;
            self.over.links.push(Some((a as u32, b as u32, Arc::new(e.clone()))));
            self.over.out.entry(a as u32).or_default().push(i);
            self.over.inc.entry(b as u32).or_default().push(i);
            self.over.by_file.entry(e.path.clone()).or_default().push(i);
        }
        debug_assert!(self.over.links.len() < NONE as usize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Random deltas leave exactly the graph that loading the result gives.
    #[test]
    fn deltas_equal_a_fresh_graph() {
        let mut seed = 7u64;
        let mut r = |n: u64| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) % n };
        let path = |i: u64| format!("f{}", i % 6);
        let node = |i: u64, v: u64| NodeRow { id: NodeId(i), kind: NodeKind::Symbol, name: format!("n{i}v{v}"), path: path(i), start: (v * 10) as u32, ..Default::default() };
        let (mut g, mut nodes, mut edges) = (CodeGraph::default(), std::collections::BTreeMap::<u64, NodeRow>::new(), Vec::<EdgeRow>::new());
        let (mut late, mut held) = (CodeGraph::default(), GraphDelta::default());
        for step in 0..600 {
            let mut d = GraphDelta::default();
            for _ in 0..r(3) { d.remove_nodes.push(NodeId(r(40))); }
            for _ in 0..r(5) { let i = r(40); if !d.remove_nodes.contains(&NodeId(i)) { d.upsert_nodes.retain(|n| n.id.0 != i); d.upsert_nodes.push(node(i, r(9))); } }
            for _ in 0..r(3) { let p = path(r(6)); if !d.replace_edges_of.contains(&p) { d.replace_edges_of.push(p); } }
            for p in d.replace_edges_of.clone() { for _ in 0..r(12) {
                // Now and then the source is in another file.
                let a = if r(4) == 0 { r(40) } else { (0..40).filter(|i| path(*i) == p).nth(r(6) as usize).unwrap() };
                d.add_edges.push(EdgeRow { src: NodeId(a), dst: NodeId(r(40)), kind: EdgeKind::Calls, path: p.as_str().into(), start: r(5) as u32, end: 9, line: 1, view: ViewId::Syntax, confidence: Confidence::Scoped, best: true, detail: String::new() });
            } }
            edges.retain(|e| !d.replace_edges_of.iter().any(|p| **p == *e.path) && !d.remove_nodes.contains(&e.src) && !d.remove_nodes.contains(&e.dst));
            for n in &d.remove_nodes { nodes.remove(&n.0); }
            for n in &d.upsert_nodes { nodes.insert(n.id.0, n.clone()); }
            edges.extend(d.add_edges.iter().filter(|e| nodes.contains_key(&e.src.0) && nodes.contains_key(&e.dst.0)).cloned());
            edges.sort();
            edges.dedup();
            // An edge needs both ends when it is written.
            d.add_edges.retain(|e| nodes.contains_key(&e.src.0) && nodes.contains_key(&e.dst.0));
            g.apply(&d);
            held.then(d.clone());
            if step % 5 == 4 { late.apply(&std::mem::take(&mut held)); }
            let want = CodeGraph::new(nodes.values().cloned().collect(), edges.clone());
            let all = |g: &CodeGraph| {
                let mut v: Vec<String> = g.nodes().map(|(i, n)| {
                    assert_eq!(g.idx(n.id), Some(i));
                    assert!(g.named(n.name()).any(|x| x.0 == i));
                    let (mut o, mut c): (Vec<EdgeRow>, Vec<EdgeRow>) = (g.out(i).map(|(e, j)| { assert_eq!((e.src(), e.dst()), (n.id, g.at(j).id)); e.row() }).collect(), g.inc(i).map(|(e, j)| { assert_eq!((e.dst(), e.src()), (n.id, g.at(j).id)); e.row() }).collect());
                    o.sort();
                    c.sort();
                    format!("{n:?} {o:?} {c:?}")
                }).collect();
                v.sort();
                for p in 0..6 { 
                    v.push(format!("{:?}", g.in_file(&path(p)).map(|n| n.1).collect::<Vec<_>>()));
                    let mut e: Vec<EdgeRow> = g.written_in(&path(p)).map(|e| e.row()).collect();
                    e.sort();
                    v.push(format!("{e:?}"));
                }
                v
            };
            assert_eq!(all(&g), all(&want), "step {step}: {d:?}");
            if held.is_empty() { assert_eq!(all(&late), all(&want), "merged, step {step}"); }
            assert_eq!((g.links(), g.edges().count(), g.nodes().count()), (want.links(), want.links(), want.len()));
            // Written anew it says the same, and can be edited on.
            if step % 7 == 6 { g = g.write(&InMemory).unwrap().into(); assert_eq!(all(&g), all(&want), "written, step {step}"); }
        }
        assert!(g.nodes().count() > 10 && g.links() > 5);
    }
}
