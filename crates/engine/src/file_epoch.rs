//! Track the changed file endpoints of a graph revision.
use super::Engine;
use aperture_model::{BlobId, CodeGraph, EdgeKind, Error, GraphDelta, NodeKind, Progress, Result};
use aperture_module_api::FileEpoch;
use std::sync::Arc;
impl Engine {
    /// Bind the persisted identity to the same graph as the local epoch.
    /// The manifest covers extraction versions, paths, contents and views.
    /// Generation alone can repeat after a rebuild or an unflushed edit.
    pub(super) fn graph_revision(
        &self,
        graph: &Arc<CodeGraph>,
        epoch: u64,
        progress: &Progress,
    ) -> Result<Option<BlobId>> {
        let state = self.state.read().unwrap();
        if state.dirty
            || state.saved.generation == 0
            || !self.loaded().is_some_and(|g| Arc::ptr_eq(&g, graph))
            || self.epoch.load(std::sync::atomic::Ordering::SeqCst) != epoch
        {
            return Ok(None);
        }
        let mut cached = self.revision.lock().unwrap();
        if let Some((last, key)) = *cached
            && last == epoch
        {
            return Ok(Some(key));
        }
        let saved = &state.saved;
        let mut key = BlobId::of(
            &postcard::to_allocvec(&(saved.schema, saved.generation))
                .map_err(|e| Error::backend("graph identity", e))?,
        );
        // Stream bounded chunks; mtime changes do not change graph rows.
        for files in saved.files.chunks(512) {
            progress.check()?;
            let items: Vec<_> = files.iter().map(|f| (&f.path, f.blob, f.key)).collect();
            key = chain(key, &items)?;
        }
        for views in saved.views.chunks(512) {
            progress.check()?;
            key = chain(key, &views)?;
        }
        for viewed in saved.viewed.chunks(512) {
            progress.check()?;
            key = chain(key, &viewed)?;
        }
        *cached = Some((epoch, key));
        Ok(Some(key))
    }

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
fn chain(key: BlobId, items: &impl serde::Serialize) -> Result<BlobId> {
    let bytes =
        postcard::to_allocvec(&(key, items)).map_err(|e| Error::backend("graph identity", e))?;
    Ok(BlobId::of(&bytes))
}
/// Capture edges before applying the delta, including edges no longer
/// present afterwards. Shared package imports depend on directory membership
/// and therefore require full dependency validation after an edit.
pub(super) fn changes(
    g: &CodeGraph,
    delta: &GraphDelta,
    epoch: u64,
    budget: usize,
) -> Option<FileEpoch> {
    // Losing the delta only forces a full comparison. Bound retained
    // identities and scratch space even for one enormous source file.
    let max = budget / 64;
    if delta.upsert_nodes.len() + delta.remove_nodes.len() > max {
        return None;
    }
    let mut affected = std::collections::BTreeSet::new();
    // A span edit can change containment even when the outer node is
    // unchanged. Include old siblings and containers as well as new nodes.
    let mut paths = std::collections::BTreeSet::new();
    paths.extend(delta.upsert_nodes.iter().map(|n| n.path.as_str()));
    paths.extend(
        delta
            .remove_nodes
            .iter()
            .chain(delta.upsert_nodes.iter().map(|n| &n.id))
            .filter_map(|id| g.idx(*id).map(|i| g.at(i).path())),
    );
    for path in paths.into_iter().filter(|p| !p.is_empty()) {
        for (_, n) in g.in_file(path) {
            affected.insert(n.id);
            if affected.len() > max {
                return None;
            }
        }
    }
    for path in &delta.replace_edges_of {
        for e in g.written_in(path).filter(|e| e.kind == EdgeKind::Imports) {
            affected.extend([g.at(e.from).id, g.at(e.to).id]);
            if affected.len() > max {
                return None;
            }
        }
    }
    for e in delta
        .add_edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Imports)
    {
        affected.extend([e.src, e.dst]);
        if affected.len() > max {
            return None;
        }
    }
    for id in delta
        .remove_nodes
        .iter()
        .copied()
        .chain(delta.upsert_nodes.iter().map(|n| n.id))
    {
        affected.insert(id);
        if affected.len() > max {
            return None;
        }
        if let Some(i) = g.idx(id)
            && g.at(i).kind == NodeKind::File
        {
            for e in g
                .leaving(i, false)
                .chain(g.reaching(i, false))
                .filter(|e| e.kind == EdgeKind::Imports)
            {
                affected.extend([g.at(e.from).id, g.at(e.to).id]);
                if affected.len() > max {
                    return None;
                }
            }
        }
    }
    Some(FileEpoch {
        epoch,
        affected: Some(Arc::new(affected)),
    })
}
