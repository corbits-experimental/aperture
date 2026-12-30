//! Reverse dependency indexing and traversal by stable identity.
use super::{Dependencies, NodeId};
// A sorted pair index supports both target lookups and updates without
// scanning all incoming edges of a high-degree target to remove one owner.
#[derive(Default)]
pub(super) struct Reverse(std::collections::BTreeSet<(NodeId, NodeId)>);
impl Reverse {
    pub(super) fn bytes(&self) -> usize {
        self.0.len() * 48
    }
    pub(super) fn update(&mut self, owner: NodeId, deps: &Dependencies, insert: bool) {
        for &(target, _) in deps.edges.iter().flatten() {
            if insert {
                self.0.insert((target, owner));
            } else {
                self.0.remove(&(target, owner));
            }
        }
    }
    pub(super) fn affected(
        &self,
        changed: &std::collections::BTreeSet<NodeId>,
        transitive: bool,
    ) -> std::collections::BTreeSet<NodeId> {
        let mut out = changed.clone();
        let mut pending: Vec<_> = changed.iter().copied().collect();
        while let Some(target) = pending.pop() {
            for &(_, source) in self
                .0
                .range((target, NodeId(0))..)
                .take_while(|(t, _)| *t == target)
            {
                if out.insert(source) && transitive {
                    pending.push(source);
                }
            }
        }
        out
    }
}
