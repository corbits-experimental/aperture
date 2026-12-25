//! How a graph answers the questions of [`GraphStore`](crate::GraphStore), for
//! every store that has the graph itself.

use crate::{Batch, Direction, EdgeQuery, NodeQuery};
use aperture_model::*;
use std::collections::BTreeSet;

pub fn nodes(g: &CodeGraph, q: &NodeQuery) -> Vec<NodeRow> {
    let ok = |n: &Node<'_>| q.kind.is_none_or(|k| n.kind == k) && q.name.as_ref().is_none_or(|x| n.name() == x)
        && q.contains.as_ref().is_none_or(|x| contains(n.qname(), x)) && q.paths.as_ref().is_none_or(|x| x.iter().any(|p| p == n.path()));
    let lim = q.limit.unwrap_or(usize::MAX);
    let take = |i: &mut dyn Iterator<Item = Node<'_>>| i.filter(ok).take(lim).map(|n| n.row()).collect();
    match (&q.ids, &q.paths, &q.name) {
        (Some(i), _, _) => take(&mut i.iter().collect::<BTreeSet<_>>().into_iter().filter_map(|i| g.node(*i))),
        (None, Some(p), _) => take(&mut p.iter().collect::<BTreeSet<_>>().into_iter().flat_map(|p| g.in_file(p)).map(|n| n.1)),
        (None, None, Some(n)) => take(&mut g.named(n).map(|n| n.1)),
        _ => take(&mut g.nodes().map(|n| n.1)),
    }
}
pub fn edges(g: &CodeGraph, q: &EdgeQuery) -> Vec<EdgeRow> {
    let mut out = vec![];
    for i in q.of.iter().collect::<BTreeSet<_>>().into_iter().filter_map(|i| g.idx(*i)) {
        let mut add = |e: Edge<'_>| if q.kinds.is_empty() || q.kinds.contains(&e.kind) { out.push(e.row()) };
        match q.direction { Direction::Out => g.leaving(i, q.best_only).for_each(&mut add), Direction::In => g.reaching(i, q.best_only).for_each(&mut add) }
    }
    out
}
/// ASCII case-insensitive substring search; `low` is lowercase.
fn contains(s: &str, low: &str) -> bool { low.is_empty() || s.as_bytes().windows(low.len()).any(|w| w.eq_ignore_ascii_case(low.as_bytes())) }

/// All rows, for stores that want them at once.
pub fn rows_of(files: &[Batch]) -> (Vec<&NodeRow>, Vec<&EdgeRow>) {
    let all = || files.iter().flat_map(|b| b.iter());
    (all().flat_map(|f| &f.nodes).collect(), all().flat_map(|f| &f.edges).collect())
}
