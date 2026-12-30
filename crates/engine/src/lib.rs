//! Indexing, resolution and queries. Sees only ports, never a concrete backend.

mod analyze;
mod call_tree;
mod facts;
mod predicate;
mod predicate_store;
mod file_epoch;
mod project;
mod query;
mod resolve;
mod state;
mod text;
mod types;
mod walk;


use std::sync::atomic::{AtomicU64, Ordering};

pub use query::*;

pub use state::{Coverage, IndexStats, now};

use aperture_model::*;
use aperture_module_api::toml_value::Config;
use aperture_module_api::*;
use aperture_store_api::*;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

#[derive(Default)]
pub struct Modules {
    pub languages: Vec<Arc<dyn LanguageModule>>,
    pub syntax: Vec<Arc<dyn SyntaxAnalysis>>,
    pub views: Vec<Arc<dyn ViewProvider>>,
    pub analyses: Vec<Arc<dyn Analysis>>,
    /// What the risk scores are made of.
    pub file_signals: Vec<Arc<dyn FileSignal>>,
    pub change_signals: Vec<Arc<dyn ChangeSignal>>,
    /// What versions of a project are compared by.
    pub measures: Vec<Arc<dyn ProjectMeasure>>,
    pub renderers: Vec<Arc<dyn Renderer>>,
    pub extensions: Vec<Arc<dyn LanguageExtension>>,
    pub indexers: Vec<Arc<dyn Indexer>>,
    /// What `[limits]` can set, as each module declares it.
    pub limits: Vec<&'static Limit>,
    /// See [`AnalysisContext::open`](aperture_module_api::AnalysisContext::open).
    pub open: Option<Opener>,
    /// Asked before an analysis runs that nobody else asked for.
    pub in_its_version: Option<InItsVersion>,
    /// What else search finds.
    pub texts: Vec<Arc<dyn TextSource>>,
    /// See [`AnalysisContext::changes`](aperture_module_api::AnalysisContext::changes).
    pub changes: Option<Compare>,
}
/// Text besides code that search finds.
pub trait TextSource: Send + Sync {
    /// What its documents are.
    fn kind(&self) -> NodeKind;
    /// All of them, for a search index that is made anew.
    fn documents(&self, e: &Engine) -> Result<Vec<TextDoc>>;
    /// What to show for those of its documents that have one of these ids.
    fn found(&self, e: &Engine, ids: &[NodeId]) -> Result<Vec<(NodeId, SymbolRef)>>;
}
/// Files and symbols that differ between two revisions; without the second
/// one, up to what is indexed now.
pub type Compare = fn(&Engine, &str, Option<&str>) -> Result<Changes>;
impl Modules {
    /// The rules of a language, by any name that a module knows it by: one
    /// module reads both `typescript` and `javascript`.
    pub fn semantics(&self, language: &str) -> &'static Semantics { self.languages.iter().find(|l| l.id() == language || l.extension(language).is_some()).map_or(&Semantics::DEFAULT, |l| l.semantics()) }
}
const NEAR: Limit = Limit::new("lookup_symbols", 256, "Symbols whose uses are looked up in the store one by one; for more the whole graph is loaded.");
pub const LIMITS: &[&Limit] = &[&NEAR, &state::FILE, &state::HOLD, &state::WALK_ANYWAY, &types::DEEP, &resolve::ROUNDS, &resolve::GUESSES, &query::LINE];
pub struct Stores {
    pub graph: Arc<dyn GraphStore>,
    pub text: Arc<dyn TextIndex>,
    pub facts: Arc<dyn FactStore>,
    pub aside: Arc<dyn Aside>,
    pub metrics: Option<Arc<dyn MetricStore>>,
    pub annotations: Arc<dyn AnnotationLog>,
    pub vcs: Option<Arc<dyn Vcs>>,
}

pub struct Engine {
    root: PathBuf,
    config: Config,
    modules: Modules,
    tests: Tests,
    stores: Stores,
    state: RwLock<state::State>,
    graph: Mutex<Option<Arc<CodeGraph>>>,
    /// What analyses keep, and the epoch of the graph that it is about.
    kept: Mutex<(u64, Kept)>,
    texts: text::Texts,
    /// Held while the graph is read from the store, so it is read once.
    loading: Mutex<()>,
    /// Refuse long work that nobody asked for.
    asks_first: std::sync::atomic::AtomicBool,
    /// Counts store changes, so a graph read during one is not kept.
    epoch: AtomicU64,
    revision: Mutex<Option<(u64, aperture_model::BlobId)>>,
    file_changes: Mutex<Option<FileEpoch>>,
    track_files: std::sync::atomic::AtomicBool,
    watcher: std::sync::OnceLock<Arc<dyn Watcher>>,
    /// Changes that the graph in memory has and the stores do not. Taken only
    /// while holding `state`.
    pending: Mutex<state::Pending>,
    resident: std::sync::atomic::AtomicBool,
}
impl Drop for Engine {
    fn drop(&mut self) { let _ = self.settle(); }
}

impl Engine {
    pub fn new(root: impl Into<PathBuf>, config: Config, modules: Modules, stores: Stores) -> Result<Self> {
        let root = root.into().canonicalize()?;
        let state = state::State::load(stores.facts.as_ref())?;
        config.limits.check(&modules.limits).map_err(Error::invalid)?;
        let texts = text::Texts::new(config.limits.share(text::KEPT));
        let tests = Tests::new(&config.tests, modules.languages.clone())?;
        Ok(Engine { root, config, modules, tests, stores, state: RwLock::new(state), graph: Mutex::new(None), kept: Default::default(), texts, loading: Mutex::new(()), asks_first: Default::default(), epoch: AtomicU64::new(0), revision: Default::default(), file_changes: Default::default(), track_files: Default::default(), watcher: Default::default(), pending: Default::default(), resident: Default::default() })
    }
    /// Let refreshes ask this instead of walking a large project. Worthwhile
    /// for processes that stay.
    pub fn watch(&self, w: Arc<dyn Watcher>) { let _ = self.watcher.set(w); }
    pub fn root(&self) -> &Path { &self.root }
    pub fn config(&self) -> &Config { &self.config }
    pub fn modules(&self) -> &Modules { &self.modules }
    pub fn stores(&self) -> &Stores { &self.stores }
    pub(crate) fn semantics(&self, language: &str) -> &'static Semantics { self.modules.semantics(language) }

    /// The whole graph. Cached until the index changes.
    pub fn code_graph(&self) -> Result<Arc<CodeGraph>> {
        let _one = self.loading.lock().unwrap();
        if let Some(g) = self.loaded() { return Ok(g); }
        let epoch = self.epoch.load(Ordering::SeqCst);
        let built = Arc::new(self.graph_store()?.graph()?);
        // Keep it only if no update began or ended meanwhile.
        let mut g = self.graph.lock().unwrap();
        if self.epoch.load(Ordering::SeqCst) == epoch { *g = Some(built.clone()); }
        Ok(built)
    }
    /// The graph, if it is already in memory.
    pub fn loaded(&self) -> Option<Arc<CodeGraph>> { self.graph.lock().unwrap().clone() }
    /// What was worked out from this very graph. Whoever holds the graph keeps
    /// it from being changed in place, so what they add is about it as well.
    pub(crate) fn kept(&self, graph: &Arc<CodeGraph>) -> Kept {
        let now = self.graph.lock().unwrap();
        let mut kept = self.kept.lock().unwrap();
        // One that is out of date already: for this request only.
        if !now.as_ref().is_some_and(|g| Arc::ptr_eq(g, graph)) { return Kept { content: kept.1.content.clone(), ..Default::default() }; }
        let epoch = self.epoch.load(Ordering::SeqCst);
        if kept.0 != epoch { kept.0 = epoch; kept.1.index = Default::default(); }
        Kept { index: kept.1.index.clone(), content: kept.1.content.clone() }
    }
    /// Free what was worked out for questions; the next ones do so again.
    pub fn rest(&self) { *self.kept.lock().unwrap() = Default::default(); }
    /// Forget the graph in memory. Call before and after changing the store.
    pub(crate) fn invalidate(&self) {
        let mut g = self.graph.lock().unwrap();
        self.epoch.fetch_add(1, Ordering::SeqCst);
        *g = None;
    }
    /// This process will stay, and call [`Engine::settle`] when it is idle.
    /// Edits then reach the stores later than the graph in memory. A crash in
    /// between loses nothing: the files are simply found changed again.
    pub fn stay(&self) { self.resident.store(true, Ordering::SeqCst); }
    /// The graph store, up to date. Do not call while holding `state`.
    pub(crate) fn graph_store(&self) -> Result<&dyn GraphStore> { self.settle()?; Ok(self.stores.graph.as_ref()) }
    /// Read-only query in the graph store's own language.
    pub fn raw(&self, query: &str) -> Result<(Vec<String>, Vec<Vec<serde_json::Value>>)> { self.graph_store()?.raw(query) }
    /// Nodes from memory if the graph is there, else from the store.
    pub fn nodes(&self, q: &NodeQuery) -> Result<Vec<NodeRow>> {
        let Some(g) = self.loaded() else { return self.graph_store()?.nodes(q) };
        Ok(answer::nodes(&g, q))
    }
    /// The best edges written in one file.
    pub(crate) fn edges_in(&self, path: &str) -> Result<Vec<EdgeRow>> {
        let Some(g) = self.loaded() else { return Ok(self.graph_store()?.edges_of_file(path)?.into_iter().filter(|e| e.best).collect()) };
        Ok(g.written_in(path).filter(|e| e.best()).map(|e| e.row()).collect())
    }
    pub fn edges(&self, q: &EdgeQuery) -> Result<Vec<EdgeRow>> {
        match self.loaded() { Some(g) => Ok(answer::edges(&g, q)), None => self.graph_store()?.edges(q) }
    }
    /// Enough of the graph to walk `depth` edges from `start`. Answers about one
    /// symbol should not have to load every edge of a large project.
    pub fn graph_near(&self, start: NodeId, dirs: &[Direction], kinds: &[EdgeKind], depth: u32) -> Result<Arc<CodeGraph>> {
        if let Some(g) = self.loaded() { return Ok(g); }
        if self.stores.graph.capabilities().at_hand { return self.code_graph(); }
        let mut seen: rustc_hash::FxHashSet<NodeId> = [start].into_iter().collect();
        let mut edges: rustc_hash::FxHashSet<EdgeRow> = Default::default();
        let mut level = vec![start];
        for _ in 0..depth {
            if level.len() > self.config.limits.size(&NEAR) { return self.code_graph(); }
            let mut next = Vec::new();
            for d in dirs {
                for e in self.graph_store()?.edges(&EdgeQuery { of: level.clone(), direction: *d, kinds: kinds.to_vec(), best_only: true })? {
                    for n in [e.src, e.dst] { if seen.insert(n) { next.push(n); } }
                    edges.insert(e);
                }
            }
            if next.is_empty() { break; }
            level = next;
        }
        let nodes = self.graph_store()?.nodes(&NodeQuery { ids: Some(seen.into_iter().collect()), ..Default::default() })?;
        Ok(Arc::new(CodeGraph::new(nodes, edges.into_iter().collect())))
    }
    pub fn language(&self, path: &str) -> Option<&Arc<dyn LanguageModule>> {
        self.modules.languages.iter().find(|l| l.matches(path))
    }
    /// Text of a project file. Refuses paths that lead outside the root.
    pub fn source(&self, path: &str) -> Result<String> { Ok(self.text(path)?.src.clone()) }
    fn text(&self, path: &str) -> Result<Arc<text::Text>> { self.texts.get(path, &self.root.join(path), || Ok(std::fs::read(self.within_root(path)?)?)) }
    /// Where a file of the project is.
    pub(crate) fn within_root(&self, path: &str) -> Result<PathBuf> {
        let p = self.root.join(path).canonicalize().map_err(|_| Error::not_found(format!("file {path}")))?;
        if !p.starts_with(&self.root) {
            return Err(Error::invalid(format!("{path} is outside the project")));
        }
        Ok(p)
    }
}
