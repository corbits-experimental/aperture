//! Runs analyses against a read-only view of the index.

use crate::Engine;
use aperture_model::*;
use aperture_module_api::*;
use aperture_store_api::*;
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use serde_json::{Map, Value};
use std::sync::Arc;

struct Facts<'a>(&'a Engine);
impl FactsView for Facts<'_> {
    fn paths(&self) -> Vec<String> { self.0.code_paths() }
    fn facts(&self, path: &str) -> Option<Arc<FileFacts>> { self.0.facts_of(path) }
    fn historical(&self, path: &str, blobs: &[BlobId]) -> Result<Vec<Option<Arc<FileFacts>>>> {
        self.0.facts_for(&blobs.iter().map(|b| (path.to_string(), *b)).collect::<Vec<_>>())
    }
    fn tokens(&self, path: &str, src: &str) -> Vec<(Span, u64)> { self.0.language(path).map(|l| l.tokens(path, src)).unwrap_or_default() }
    fn parse(&self, path: &str, src: &str) -> Option<aperture_module_api::tree_sitter::Tree> { let l = self.0.language(path)?; self.0.texts.tree(path, src, || l.parse(path, src)) }
    fn frames(&self, path: &str) -> &'static [(&'static str, &'static str)] { self.0.language(path).map_or(&[], |l| l.frames()) }
    fn opaque(&self, path: &str) -> Option<(&'static str, &'static [(&'static str, &'static str)])> { self.0.language(path)?.opaque() }
    fn vocabulary(&self, path: &str) -> Option<&'static aperture_module_api::Vocabulary> { Some(self.0.language(path)?.vocabulary()) }
    fn limits(&self) -> &Limits { &self.0.config.limits }
    fn language(&self, path: &str) -> Option<&'static str> { Some(self.0.language(path)?.id()) }
    fn extension(&self, language: &str) -> Result<&'static str> {
        if language.is_empty() { return Err(Error::invalid("a piece of code needs `language`")); }
        self.0.modules.languages.iter().find_map(|l| l.extension(language)).ok_or_else(|| Error::invalid(format!("language `{language}` is not supported")))
    }
    fn source(&self, path: &str) -> Option<String> { self.0.source(path).ok() }
    fn source_now(&self, path: &str) -> Option<(String, bool)> { self.0.source_now(path) }
}

impl Engine {
    pub fn analyses(&self) -> Vec<Manifest> { self.modules.analyses.iter().map(|a| a.manifest()).collect() }
    pub fn analyze(&self, id: &str, params: &Map<String, Value>) -> Result<Report> { self.analyze_within(id, params, &[], &Memo::default()) }
    /// `outer` are the analyses that wait for this one.
    fn analyze_within(&self, id: &str, params: &Map<String, Value>, outer: &[&str], memo: &Memo) -> Result<Report> {
        if outer.contains(&id) { return Err(Error::invalid(format!("`{id}` contains itself: {} → {id}", outer.join(" → ")))); }
        let a = self.modules.analyses.iter().find(|a| a.manifest().id == id).ok_or_else(|| {
            let known: Vec<String> = self.modules.analyses.iter().map(|a| a.manifest().id).collect();
            Error::not_found(format!("analysis `{id}`; available: {}", known.join(", ")))
        })?;
        let m = a.manifest();
        if m.needs_history && self.stores.vcs.as_ref().is_none_or(|v| !matches!(v.head(), Ok(Some(_)))) {
            return Err(Error::invalid(format!("{id} needs a Git repository with at least one commit")));
        }
        let files = Facts(self);
        let stack: Vec<&str> = outer.iter().copied().chain([id]).collect();
        // The project's own habits first, then what this call asks for.
        let mut given = self.config.defaults.get(id).cloned().unwrap_or_default();
        given.extend(params.clone());
        let params = Params::build(&m, &given)?;
        self.known_path(id, &m, &params)?;
        let graph = || Ok(memo.get("graph", || self.code_graph())?.as_ref().clone());
        a.run(&AnalysisContext { id, nested: !outer.is_empty(), analyses: &self.modules.analyses, file_signals: &self.modules.file_signals, change_signals: &self.modules.change_signals, tests: &self.tests, memo,
            // One graph for the whole request, also if an edit arrives meanwhile.
            load_graph: &graph, load_kept: &|| Ok(self.kept(&graph()?)), files: &files, config: &self.config, vcs: self.stores.vcs.as_deref(), metrics: self.stores.metrics.as_deref(), params,
            run: &|id, p| self.analyze_within(id, p.as_object().unwrap_or(&Map::new()), &stack, memo), changes: &|a, b| self.changes(a, b) })
    }
    /// To find nothing where there is nothing would look like good news. What
    /// a change removed may only be there in the older version.
    fn known_path(&self, id: &str, m: &Manifest, params: &Params) -> Result<()> {
        let has = |n: &str| m.params.iter().any(|p| p.name == n);
        if !has("path") || has("from") && !params.str("from").is_empty() { return Ok(()); }
        let given = params.str("path");
        let p = given.trim_end_matches('/').trim_start_matches("./");
        if p.is_empty() || p == "." { return Ok(()); }
        let g = globset::Glob::new(p).map_err(|e| Error::invalid(format!("path: {e}")))?.compile_matcher();
        let s = self.state.read().unwrap();
        // Without an index there is nothing to say about any path.
        if s.saved.files.is_empty() || s.saved.files.iter().any(|f| f.path == p || f.path.strip_prefix(p).is_some_and(|r| r.starts_with('/')) || g.is_match(&f.path)) { return Ok(()); }
        Err(Error::not_found(format!("`path` of {id}: the project has no file or directory \"{given}\"")))
    }
    pub fn render(&self, r: &Report, format: &str) -> Result<String> {
        let f = self.modules.renderers.iter().find(|x| x.id() == format).ok_or_else(|| Error::not_found(format!("format `{format}`; available: {}", self.modules.renderers.iter().map(|r| r.id()).collect::<Vec<_>>().join(", "))))?;
        if !f.supports(&r.shape) {
            let ok: Vec<_> = self.modules.renderers.iter().filter(|x| x.supports(&r.shape)).map(|x| x.id()).collect();
            return Err(Error::invalid(format!("{format} cannot show this result; try {}", ok.join(", "))));
        }
        f.render(r)
    }

    /// Facts for any blobs, from the cache or Git. The path chooses the grammar.
    pub fn facts_for(&self, want: &[(String, BlobId)]) -> Result<Vec<Option<Arc<FileFacts>>>> {
        let keys: Vec<Option<FactKey>> = want.iter().map(|(p, b)| self.extractor(p).map(|extractor| FactKey { blob: *b, extractor })).collect();
        let mut uniq: Vec<FactKey> = keys.iter().flatten().copied().collect();
        uniq.sort();
        uniq.dedup();
        let hit = self.facts(&uniq)?;
        let mut out: FxHashMap<FactKey, Arc<FileFacts>> = uniq.iter().zip(hit).filter_map(|(k, f)| Some((*k, f?))).collect();
        let mut need: Vec<(&str, FactKey)> = want.iter().zip(&keys).filter_map(|((p, _), k)| Some((p.as_str(), (*k)?))).filter(|(_, k)| !out.contains_key(k)).collect();
        need.sort_by_key(|n| n.1);
        need.dedup_by_key(|n| n.1);
        if !need.is_empty() && let Some(v) = &self.stores.vcs {
            for part in need.chunks(2000) {
                let blobs = v.blobs(&part.iter().map(|n| n.1.blob).collect::<Vec<_>>())?;
                let made: Vec<(FactKey, FileFacts)> = part.par_iter().zip(blobs).filter_map(|((p, k), b)| {
                    let b = b.filter(|b| b.len() < 3 << 20)?;
                    Some((*k, self.extract(p, std::str::from_utf8(&b).ok()?)?))
                }).collect();
                self.writing(|put| made.par_iter().for_each(|(k, f)| if let Ok(p) = self.put(*k, f) { put(p); }))?;
                out.extend(made.into_iter().map(|(k, f)| (k, Arc::new(f))));
            }
        }
        Ok(keys.into_iter().map(|k| out.get(&k?).cloned()).collect())
    }
}
