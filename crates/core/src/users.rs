//! Who uses whom as code runs, not only as it is written.

use aperture_model::*;
use crate::around::{callable, is_type};
use rayon::prelude::*;
use std::sync::Arc;

/// `trust` in tenths: whole numbers add up the same in any order.
pub fn tenths(c: Confidence) -> u64 { match c { Confidence::Exact => 10, Confidence::Scoped => 9, Confidence::Heuristic => 3 } }
/// How much a reference counts, by how sure it is.
pub fn trust(c: Confidence) -> f64 { tenths(c) as f64 / 10.0 }
/// Uses as they run, not only as they are written: a call of an interface
/// method reaches its implementations, a function in a table goes where the
/// table goes, what a property of an object in a function names is named by
/// that function, and `new T()` runs the constructor. Imports are left out.
pub struct Uses { pub graph: Arc<CodeGraph>, pub dispatch: Arc<Dispatch>, pub within: Arc<Within> }
/// Data that stand in a function, and constructors in their types.
pub struct Within { data: Both, makers: Both }
/// Pairs, to be read from either side.
struct Both { to: Vec<(u32, u32)>, from: Vec<(u32, u32)> }
impl Both {
    fn new(mut to: Vec<(u32, u32)>) -> Self { let mut from: Vec<_> = to.iter().map(|(a, b)| (*b, *a)).collect(); to.sort_unstable(); from.sort_unstable(); Both { to, from } }
    fn of(v: &[(u32, u32)], i: usize) -> impl Iterator<Item = usize> + '_ { let i = i as u32; v[v.partition_point(|x| x.0 < i)..].iter().take_while(move |x| x.0 == i).map(|x| x.1 as usize) }
}
impl Within {
    pub fn new(g: &CodeGraph) -> Self {
        let inside = |i: usize| g.out(i).filter(|(e, _)| e.kind == EdgeKind::Contains).map(|x| x.1).filter(|j| g.at(*j).kind == NodeKind::Symbol);
        let data = g.par_nodes().filter(|(_, n)| callable(n)).flat_map_iter(|(f, _)| {
            let (mut out, mut at) = (vec![], vec![f]);
            while let Some(i) = at.pop() { for j in inside(i) { let n = g.at(j); if !callable(&n) && !is_type(&n) { out.push((f as u32, j as u32)); at.push(j); } } }
            out
        }).collect();
        let makers = g.par_nodes().filter(|(_, n)| is_type(n)).flat_map_iter(|(t, _)| inside(t).filter(|j| SymbolKind::parse(g.at(*j).sub()) == Some(SymbolKind::Constructor)).map(move |j| (t as u32, j as u32)).collect::<Vec<_>>()).collect();
        Within { data: Both::new(data), makers: Both::new(makers) }
    }
    /// The function that this property, or other datum, stands in.
    pub fn function(&self, datum: usize) -> Option<usize> { Both::of(&self.data.from, datum).next() }
    fn data(&self, function: usize) -> impl Iterator<Item = usize> + '_ { Both::of(&self.data.to, function) }
    fn makers(&self, of: usize) -> impl Iterator<Item = usize> + '_ { Both::of(&self.makers.to, of) }
    fn makes(&self, constructor: usize) -> impl Iterator<Item = usize> + '_ { Both::of(&self.makers.from, constructor) }
}
impl Uses {
    /// How much a call counts for one of the `n` methods that it may run.
    fn share(c: Confidence, n: usize) -> f64 { trust(c) * (1.0 / n.max(1) as f64).max(trust(Confidence::Heuristic)) }
    fn written<'a>(it: impl Iterator<Item = (Edge<'a>, usize)>) -> impl Iterator<Item = (Edge<'a>, usize)> { it.filter(|(e, _)| e.kind.is_use() && e.detail() != "import") }
    /// Users of a symbol, and how likely each one is.
    pub fn of(&self, i: usize) -> impl Iterator<Item = (usize, f64)> + '_ {
        Self::written(self.graph.inc(i)).map(|(e, j)| (j, trust(e.confidence())))
            .chain(self.within.makes(i).flat_map(|t| self.graph.inc(t).filter(|(e, _)| e.kind == EdgeKind::Calls).map(|(e, j)| (j, trust(e.confidence())))))
            .chain(self.dispatch.above(i).flat_map(move |m| { let n = self.dispatch.below(m).len(); self.graph.inc(m).filter(|(e, _)| e.kind == EdgeKind::Calls).map(move |(e, j)| (j, Self::share(e.confidence(), n))) }))
            .chain(self.dispatch.holder(i).map(|h| (h, trust(Confidence::Scoped))))
            .flat_map(|(j, p)| std::iter::once((j, p)).chain(self.within.function(j).map(move |f| (f, p))))
    }
    /// What a symbol uses, likewise.
    pub fn by(&self, i: usize) -> impl Iterator<Item = (usize, f64)> + '_ {
        std::iter::once(i).chain(self.within.data(i)).flat_map(|i| Self::written(self.graph.out(i))).flat_map(move |(e, j)| {
            let n = if e.kind == EdgeKind::Calls { self.dispatch.below(j).len() } else { 0 };
            let made = (e.kind == EdgeKind::Calls).then(|| self.within.makers(j)).into_iter().flatten();
            std::iter::once(j).chain(made).map(move |j| (j, trust(e.confidence()))).chain(self.dispatch.below(j).take(n).map(move |o| (o, Self::share(e.confidence(), n))))
        }).chain(self.dispatch.holds(i).map(|h| (h, trust(Confidence::Scoped))))
    }
    /// Places that may call it only by way of a supertype.
    pub fn dispatched(&self, i: usize) -> impl Iterator<Item = (Edge<'_>, usize)> + '_ { self.dispatch.above(i).flat_map(|m| self.graph.inc(m).filter(|(e, _)| e.kind == EdgeKind::Calls)) }
}
