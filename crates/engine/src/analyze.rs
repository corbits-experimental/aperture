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
    fn file_epoch(&self, graph:&Arc<CodeGraph>)->Option<FileEpoch>{ self.0.file_epoch(graph) }
    fn graph_revision(&self, graph:&Arc<CodeGraph>, epoch:u64, progress:&Progress)->Result<Option<BlobId>> { self.0.graph_revision(graph, epoch, progress) }
    fn predicate_shards(&self,slot:PredicateSlot,shards:&[u8])->Result<Vec<Option<Vec<u8>>>>{ self.0.predicate_shards(slot,shards) }
    fn publish_predicate(&self,slot:PredicateSlot,data:Vec<(u8,Vec<u8>)>)->Result<()>{ self.0.publish_predicate(slot,data) }
    fn materialize(&self, p: FileProjection<'_>, progress: &Progress) -> Result<PredicateBatch> { self.0.projected(p, progress) }
    fn paths(&self) -> Vec<String> { self.0.code_paths() }
    fn facts(&self, path: &str) -> Option<Arc<FileFacts>> { self.0.facts_of(path) }
    fn may_read_history(&self) -> Result<()> {
        if !self.0.asks_first() || self.0.stores.facts.meta(HISTORY)?.is_some_and(|by| self.0.readers().is_ok_and(|r| r.1 == by)) { return Ok(()); }
        Err(Error::invalid("the earlier versions of the functions were not read yet, and this question needs them. Read them once with `aperture index`; with a long history it takes minutes, and it can be stopped and goes on from there. Or add --auto-index to do it now"))
    }
    fn history_was_read(&self) -> Result<()> { self.0.stores.facts.set_meta(&[(HISTORY, &self.0.readers()?.1)]) }
    fn historical(&self, path: &str, blobs: &[BlobId]) -> Result<Vec<Option<Arc<FileFacts>>>> {
        self.0.facts_for(&blobs.iter().map(|b| (path.to_string(), *b)).collect::<Vec<_>>())
    }
    fn bodies(&self, path: &str, blobs: &[BlobId]) -> Result<Vec<Option<Bodies>>> { self.0.bodies(path, blobs) }
    fn tokens(&self, path: &str, src: &str) -> Vec<(Span, u64)> { self.0.language(path).map(|l| l.tokens(path, src)).unwrap_or_default() }
    fn parse(&self, path: &str, src: &str) -> Option<aperture_module_api::tree_sitter::Tree> { let l = self.0.language(path)?; self.0.texts.tree(path, src, || l.parse(path, src)) }
    fn frames(&self, path: &str) -> &'static [(&'static str, &'static str)] { self.0.language(path).map_or(&[], |l| l.frames()) }
    fn opaque(&self, path: &str) -> Option<(&'static str, &'static [(&'static str, &'static str)])> { self.0.language(path)?.opaque() }
    fn vocabulary(&self, path: &str) -> Option<&'static aperture_module_api::Vocabulary> { Some(self.0.language(path)?.vocabulary()) }
    fn semantics(&self, language: &str) -> &'static Semantics { self.0.semantics(language) }
    fn languages(&self) -> Vec<&'static str> { self.0.modules.languages.iter().map(|l| l.id()).collect() }
    fn packages(&self) -> Vec<Package> {
        let paths = self.0.paths();
        let view = Files { engine: self.0, paths: &paths };
        self.0.modules.languages.iter().flat_map(|l| l.packages(&view)).collect()
    }
    fn limits(&self) -> &Limits { &self.0.config.limits }
    fn language(&self, path: &str) -> Option<&'static str> { Some(self.0.language(path)?.id()) }
    fn extension(&self, language: &str) -> Result<&'static str> {
        if language.is_empty() { return Err(Error::invalid("a piece of code needs `language`")); }
        self.0.modules.languages.iter().find_map(|l| l.extension(language)).ok_or_else(|| Error::invalid(format!("language `{language}` is not supported")))
    }
    fn source(&self, path: &str) -> Option<String> { self.0.source(path).ok() }
    fn source_now(&self, path: &str) -> Option<(String, bool)> { self.0.source_now(path) }
    fn beside(&self, path: &str) -> Option<(Vec<u8>, std::time::SystemTime)> { let p = self.0.root().join(path); Some((std::fs::read(&p).ok()?, std::fs::metadata(&p).ok()?.modified().ok()?)) }
    fn root(&self) -> Option<&std::path::Path> { Some(self.0.root()) }
    fn written(&self, path: &str) -> Option<std::time::SystemTime> { std::fs::metadata(self.0.root().join(path)).ok()?.modified().ok() }
}

/// The files as the index has them.
struct Files<'a> { engine: &'a Engine, paths: &'a [String] }
impl ProjectView for Files<'_> {
    fn exists(&self, p: &str) -> bool { self.paths.binary_search_by(|x| x.as_str().cmp(p)).is_ok() }
    fn read(&self, p: &str) -> Option<String> { if self.exists(p) { std::fs::read_to_string(self.engine.root().join(p)).ok() } else { None } }
    fn paths(&self) -> &[String] { self.paths }
}

/// The parameters with `subject` as the one that says what it is about.
fn with_subject(m: &Manifest, subject: &str, params: &Map<String, Value>) -> Result<Map<String, Value>> {
    let accepts = || m.params.iter().map(|p| format!("{}=…", p.name)).collect::<Vec<_>>().join(" ");
    let p = m.subject().ok_or_else(|| Error::invalid(format!("what is `{subject}`? {} is not about one thing; it accepts: {}", m.id, accepts())))?;
    if params.contains_key(&p.name) { return Err(Error::invalid(format!("both `{subject}` and `{}` say what {} is about", p.name, m.id))); }
    let mut params = params.clone();
    params.insert(p.name.clone(), subject.into());
    Ok(params)
}

/// Kept with the facts, once those of all versions are there.
/// By whom: another version of the program has to read it again.
const HISTORY: &str = "history was read";
impl Engine {
    /// Whether long work that nobody asked for is refused.
    pub fn asks_first(&self) -> bool { self.asks_first.load(std::sync::atomic::Ordering::Relaxed) }
    pub fn ask_first(&self, yes: bool) { self.asks_first.store(yes, std::sync::atomic::Ordering::Relaxed); }
    pub fn indexed(&self) -> bool { self.state.read().unwrap().saved.generation > 0 }
    pub fn has_history(&self) -> bool { self.stores.vcs.as_ref().is_some_and(|v| matches!(v.head(), Ok(Some(_)))) }
    pub fn analyses(&self) -> Vec<Manifest> { self.modules.analyses.iter().map(|a| a.manifest()).collect() }
    pub fn analyze(&self, id: &str, params: &Map<String, Value>) -> Result<Report> { self.analyze_with(id, None, params, &Progress::default()) }
    /// The same for someone who wants to know how far it is, or may stop it;
    /// and with what it is about given without a name.
    pub fn analyze_with(&self, id: &str, subject: Option<&str>, params: &Map<String, Value>, watch: &Progress) -> Result<Report> {
        let r = match subject { Some(s) => self.analyze_within(id, &self.about(id, s, params)?, &[], &Memo::default(), watch), None => self.analyze_within(id, params, &[], &Memo::default(), watch) };
        // Parts that were stopped would look like parts that failed.
        watch.check()?;
        r
    }
    /// `outer` are the analyses that wait for this one.
    fn analyze_within(&self, id: &str, params: &Map<String, Value>, outer: &[&str], memo: &Memo, watch: &Progress) -> Result<Report> {
        watch.check()?;
        if outer.contains(&id) { return Err(Error::invalid(format!("`{id}` contains itself: {} → {id}", outer.join(" → ")))); }
        let a = self.modules.analyses.iter().find(|a| a.manifest().id == id).ok_or_else(|| {
            Error::not_found(catalogue::unknown(&self.analyses(), id))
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
        let mut params = Params::build(&m, &given)?;
        self.look_up(&m, &mut params)?;
        let graph = || Ok(memo.get("graph", || { let _step = watch.step("load the graph", 0); self.code_graph() })?.as_ref().clone());
        let cx = AnalysisContext { id, nested: !outer.is_empty(), analyses: &self.modules.analyses, file_signals: &self.modules.file_signals, measures: &self.modules.measures, change_signals: &self.modules.change_signals, tests: &self.tests, memo,
            // One graph for the whole request, also if an edit arrives meanwhile.
            load_graph: &graph, load_kept: &|| Ok(self.kept(&graph()?)), files: &files, config: &self.config, vcs: self.stores.vcs.as_deref(), metrics: self.stores.metrics.as_deref(), params, progress: watch,
            ask_language: &|l, c, p| self.ask_language(l, c, None, p.as_object().unwrap_or(&Map::new()), watch),
            run: &|id, p| self.analyze_within(id, p.as_object().unwrap_or(&Map::new()), &stack, memo, watch), changes: &|a, b| self.modules.changes.ok_or_else(|| Error::invalid("versions cannot be compared here"))?(self, a, b), open: &|files, at| self.modules.open.ok_or_else(|| Error::invalid("other files cannot be opened here"))?(files, &self.config, self.stores.facts.clone(), at.and_then(|at| Some((self.stores.vcs.clone()?, at)))) };
        let mut r = match self.modules.in_its_version { Some(f) if outer.is_empty() => f(&cx)?, _ => None }.map_or_else(|| a.run(&cx), Ok)?;
        // A part leaves the last word to its report.
        if !outer.is_empty() { r.next = None; }
        Ok(r)
    }
    /// Asks what only a language's own tools know; see [`LanguageExtension`].
    pub fn ask_language(&self, language: &str, command: &str, subject: Option<&str>, given: &Map<String, Value>, progress: &Progress) -> Result<Value> {
        let all = &self.modules.extensions;
        let x = all.iter().find(|x| x.language() == language).ok_or_else(|| Error::not_found(format!("extension for `{language}`; available: {}", all.iter().map(|x| x.language()).collect::<Vec<_>>().join(", "))))?;
        let commands = x.commands();
        let m = commands.iter().find(|m| m.id == command).ok_or_else(|| Error::not_found(format!("command `{command}`; available: {}", commands.iter().map(|m| m.id.as_str()).collect::<Vec<_>>().join(", "))))?;
        let given = match subject { Some(s) => with_subject(m, s, given)?, None => given.clone() };
        let params = Params::build(m, &given)?;
        if let Some(p) = m.params.iter().find(|p| p.default == "" && params.str(&p.name).is_empty()) { return Err(Error::invalid(format!("{command} needs `{}`: {}", p.name, p.help))); }
        let mut files = vec![];
        let path = params.str("path").trim_start_matches("./");
        if !path.is_empty() {
            let ok = within(path)?;
            files = self.code_paths().into_iter().filter(|f| ok(f) && self.language(f).is_some_and(|l| l.id() == language)).collect();
            // A file may be asked about by name whether it is indexed or not.
            if files.is_empty() && !self.root().join(path).is_dir() { files.push(path.into()); }
            if files.is_empty() { return Err(Error::not_found(format!("{language} files under `{path}`"))); }
        }
        let _step = progress.step(format!("ask {language} for `{command}`"), 0);
        x.run(&Asked { root: self.root(), command, params, files, limits: &self.config.limits, progress })
    }
    /// The parameters with what the analysis is about among them.
    fn about(&self, id: &str, subject: &str, params: &Map<String, Value>) -> Result<Map<String, Value>> {
        // An unknown name is explained where it is looked up.
        match self.modules.analyses.iter().map(|a| a.manifest()).find(|m| m.id == id) { Some(m) => with_subject(&m, subject, params), None => Ok(params.clone()) }
    }
    /// Paths have to exist, and symbols become their ids.
    fn look_up(&self, m: &Manifest, params: &mut Params) -> Result<()> {
        // What a change removed may only be there in the older version.
        let old = m.params.iter().any(|p| p.takes() == Takes::Revision && !params.str(&p.name).is_empty());
        for p in &m.params {
            let given = params.str(&p.name).to_string();
            if given.is_empty() { continue; }
            match p.takes() {
                Takes::Path if !old => self.known_path(&m.id, &p.name, &given)?,
                Takes::Symbol if NodeId::from_hex(&given).is_none() && !self.has_file(&given) => { let id = self.select(&given)?.id.to_string(); params.0.insert(p.name.clone(), id.into()); }
                Takes::Revision if self.is_path(&given) && self.revision(&given).is_none() => return Err(Error::invalid(format!("`{given}` is a path; `{}` of {} takes a revision, such as main", p.name, m.id))),
                _ => {}
            }
        }
        Ok(())
    }
    fn revision(&self, r: &str) -> Option<()> { self.stores.vcs.as_ref()?.position(r).ok().map(|_| ()) }
    fn is_path(&self, p: &str) -> bool { let p = p.trim_end_matches('/').trim_start_matches("./"); self.state.read().unwrap().saved.files.iter().any(|f| f.path == p || f.path.strip_prefix(p).is_some_and(|r| r.starts_with('/'))) }
    pub fn is_directory(&self, p: &str) -> bool { !self.has_file(p) && self.is_path(p) }
    /// To find nothing where there is nothing would look like good news.
    fn known_path(&self, id: &str, name: &str, given: &str) -> Result<()> {
        let p = given.trim_end_matches('/').trim_start_matches("./");
        if p.is_empty() || p == "." { return Ok(()); }
        let g = globset::Glob::new(p).map_err(|e| Error::invalid(format!("path: {e}")))?.compile_matcher();
        // `main` is there, but elsewhere than a path would be.
        let revision = || !p.contains(['*', '?']) && self.revision(given).is_some();
        let s = self.state.read().unwrap();
        // Without an index there is nothing to say about any path.
        if s.saved.files.is_empty() || s.saved.files.iter().any(|f| f.path == p || f.path.strip_prefix(p).is_some_and(|r| r.starts_with('/')) || g.is_match(&f.path)) { return Ok(()); }
        drop(s);
        Err(if revision() { Error::invalid(format!("`{given}` is a revision; `{name}` of {id} takes a path")) } else { Error::not_found(format!("`{name}` of {id}: the project has no file or directory \"{given}\"")) })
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
                    let b = b.filter(|b| b.len() < crate::facts::LARGEST)?;
                    Some((*k, self.extract(p, std::str::from_utf8(&b).ok()?)?))
                }).collect();
                self.writing(|put| made.par_iter().for_each(|(k, f)| if let Ok(p) = self.put(*k, f) { put(p); }))?;
                out.extend(made.into_iter().map(|(k, f)| (k, Arc::new(f))));
            }
        }
        Ok(keys.into_iter().map(|k| out.get(&k?).cloned()).collect())
    }
}
