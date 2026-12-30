//! Track the changed file endpoints of a graph revision.
use super::Engine;
use aperture_model::{CodeGraph, EdgeKind, GraphDelta, NodeKind};
use aperture_module_api::FileEpoch;
use std::sync::Arc;
impl Engine {
    pub(super) fn file_epoch(&self, graph: &Arc<CodeGraph>) -> Option<FileEpoch> {
        let current = self.graph.lock().unwrap();
        if !current.as_ref().is_some_and(|g| Arc::ptr_eq(g, graph)) {
            return None;
        }
        self.track_files
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let epoch = self.epoch.load(std::sync::atomic::Ordering::SeqCst);
        let affected = self
            .file_changes
            .lock()
            .unwrap()
            .as_ref()
            .filter(|e| e.epoch == epoch)
            .and_then(|e| e.affected.clone());
        Some(FileEpoch { epoch, affected })
    }
}
/// Capture edges before applying the delta, including edges no longer
/// present afterwards. Shared package imports depend on directory membership
/// and therefore require full dependency validation after an edit.
pub(super) fn changes(g: &CodeGraph, delta: &GraphDelta, epoch: u64) -> FileEpoch {
    let mut affected = std::collections::BTreeSet::new();
    for path in &delta.replace_edges_of {
        for e in g.written_in(path).filter(|e| e.kind == EdgeKind::Imports) {
            affected.extend([g.at(e.from).id, g.at(e.to).id]);
        }
    }
    for e in delta
        .add_edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Imports)
    {
        affected.extend([e.src, e.dst]);
    }
    for id in delta
        .remove_nodes
        .iter()
        .copied()
        .chain(delta.upsert_nodes.iter().map(|n| n.id))
    {
        affected.insert(id);
        if let Some(i) = g.idx(id)
            && g.at(i).kind == NodeKind::File
        {
            for e in g
                .leaving(i, false)
                .chain(g.reaching(i, false))
                .filter(|e| e.kind == EdgeKind::Imports)
            {
                affected.extend([g.at(e.from).id, g.at(e.to).id]);
            }
        }
    }
    FileEpoch {
        epoch,
        affected: Some(Arc::new(affected)),
    }
}
