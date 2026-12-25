//! Raw Cypher queries over a graph store that has no query language: they are
//! answered from a copy in Ladybug, made when someone first asks and thrown
//! away by the next change. Who never asks pays nothing.

use aperture_model::*;
use aperture_store_api::*;
use aperture_store_ladybug::LadybugGraph;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub struct Cypher { graph: Arc<dyn GraphStore>, dir: PathBuf, limits: Limits, copy: Mutex<Option<LadybugGraph>> }
impl Cypher {
    /// `dir` is where the copy goes.
    pub fn over(graph: Arc<dyn GraphStore>, dir: PathBuf, limits: Limits) -> Self { Cypher { graph, dir, limits, copy: Mutex::new(None) } }
    /// Forget the copy, then change the graph; so no crash leaves an old one.
    fn changing<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let mut copy = self.copy.lock().unwrap();
        *copy = None;
        if self.dir.exists() { std::fs::remove_dir_all(&self.dir)?; }
        f()
    }
}
impl GraphStore for Cypher {
    fn capabilities(&self) -> GraphCapabilities { GraphCapabilities { raw_dialect: Some("cypher"), ..self.graph.capabilities() } }
    fn fill(&self, files: &mut dyn Iterator<Item = Batch>) -> Result<()> { self.changing(|| self.graph.fill(files)) }
    fn apply(&self, d: &GraphDelta) -> Result<()> { self.changing(|| self.graph.apply(d)) }
    fn clear(&self) -> Result<()> { self.changing(|| self.graph.clear()) }
    fn graph(&self) -> Result<CodeGraph> { self.graph.graph() }
    fn nodes(&self, q: &NodeQuery) -> Result<Vec<NodeRow>> { self.graph.nodes(q) }
    fn edges(&self, q: &EdgeQuery) -> Result<Vec<EdgeRow>> { self.graph.edges(q) }
    fn edges_of_file(&self, path: &str) -> Result<Vec<EdgeRow>> { self.graph.edges_of_file(path) }
    fn all_edges(&self) -> Result<Vec<EdgeRow>> { self.graph.all_edges() }
    fn raw(&self, query: &str) -> Result<(Vec<String>, Vec<Vec<serde_json::Value>>)> {
        let mut copy = self.copy.lock().unwrap();
        if copy.is_none() {
            // The name is written last, so one that is there is complete.
            let whole = self.dir.join("CURRENT").exists();
            let l = LadybugGraph::open(&self.dir, &self.limits)?;
            if !whole { l.fill(&mut self.graph.graph()?.batches())?; }
            *copy = Some(l);
        }
        copy.as_ref().expect("just made").raw(query)
    }
}
