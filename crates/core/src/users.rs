//! Who uses whom as code runs, not only as it is written.

use aperture_model::*;
use std::sync::Arc;

/// `trust` in tenths: whole numbers add up the same in any order.
pub fn tenths(c: Confidence) -> u64 { match c { Confidence::Exact => 10, Confidence::Scoped => 9, Confidence::Heuristic => 3 } }
/// How much a reference counts, by how sure it is.
pub fn trust(c: Confidence) -> f64 { tenths(c) as f64 / 10.0 }
/// Uses as they run, not only as they are written: a call of an interface
/// method reaches its implementations, and a function in a table goes where
/// the table goes. Imports are left out.
pub struct Uses { pub graph: Arc<CodeGraph>, pub dispatch: Arc<Dispatch> }
impl Uses {
    /// How much a call counts for one of the `n` methods that it may run.
    fn share(c: Confidence, n: usize) -> f64 { trust(c) * (1.0 / n.max(1) as f64).max(trust(Confidence::Heuristic)) }
    fn written<'a>(it: impl Iterator<Item = (Edge<'a>, usize)>) -> impl Iterator<Item = (Edge<'a>, usize)> { it.filter(|(e, _)| e.kind.is_use() && e.detail() != "import") }
    /// Users of a symbol, and how likely each one is.
    pub fn of(&self, i: usize) -> impl Iterator<Item = (usize, f64)> + '_ {
        Self::written(self.graph.inc(i)).map(|(e, j)| (j, trust(e.confidence())))
            .chain(self.dispatch.above(i).flat_map(move |m| { let n = self.dispatch.below(m).len(); self.graph.inc(m).filter(|(e, _)| e.kind == EdgeKind::Calls).map(move |(e, j)| (j, Self::share(e.confidence(), n))) }))
            .chain(self.dispatch.holder(i).map(|h| (h, trust(Confidence::Scoped))))
    }
    /// What a symbol uses, likewise.
    pub fn by(&self, i: usize) -> impl Iterator<Item = (usize, f64)> + '_ {
        Self::written(self.graph.out(i)).flat_map(move |(e, j)| {
            let n = if e.kind == EdgeKind::Calls { self.dispatch.below(j).len() } else { 0 };
            std::iter::once((j, trust(e.confidence()))).chain(self.dispatch.below(j).take(n).map(move |o| (o, Self::share(e.confidence(), n))))
        }).chain(self.dispatch.holds(i).map(|h| (h, trust(Confidence::Scoped))))
    }
    /// Places that may call it only by way of a supertype.
    pub fn dispatched(&self, i: usize) -> impl Iterator<Item = (Edge<'_>, usize)> + '_ { self.dispatch.above(i).flat_map(|m| self.graph.inc(m).filter(|(e, _)| e.kind == EdgeKind::Calls)) }
}
