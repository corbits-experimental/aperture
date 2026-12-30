//! Membership and enumeration for graph-backed predicate domains.
use super::{Setting, callable, is_type};
use aperture_model::{Node, NodeKind};
pub(super) fn accepts(kind: &str, n: &Node) -> bool {
    match kind {
        "file" => n.kind == NodeKind::File,
        "function" => callable(n),
        "type" => is_type(n),
        "symbol" => n.kind == NodeKind::Symbol,
        _ => false,
    }
}

pub(super) fn domain(s: &Setting, kind: &str) -> Vec<u32> {
    s.graph
        .nodes()
        .filter(|(_, n)| accepts(kind, n))
        .map(|(i, _)| i as u32)
        .collect()
}
