//! Projects opened beside this one, to look something up in them: an older
//! version, or the examples of a rule.

use crate::{Aperture, memory_stores, modules};
use aperture_model::*;
use aperture_module_api::toml_value::Config;
use aperture_module_api::*;
use aperture_store_api::{BlameLine, CommitChanges, FactKey, FactStore, FileChange, Hunk, LineCount, TextDoc, TextHit, TextIndex, Vcs};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Runs what is handed to it, for only an analysis gets to see a project.
#[derive(Default)]
struct Works { waiting: Mutex<(u64, HashMap<u64, Work>)> }
struct Door(Arc<Works>);
const DOOR: &str = "beside";
impl Analysis for Door {
    fn manifest(&self) -> Manifest { Manifest::new(DOOR, "").param("work", "which one", 0u64) }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let work = self.0.waiting.lock().unwrap().1.remove(&(cx.params.usize("work") as u64)).ok_or_else(|| Error::invalid("asked twice"))?;
        work(cx).map(|_| Report::new("", Shape::Table { columns: vec![], rows: vec![] }))
    }
}

/// What the project knows about the text of files holds here too. What is
/// found out here stays here.
struct Shared { ours: Arc<dyn FactStore>, theirs: Arc<dyn FactStore> }
impl FactStore for Shared {
    fn get_many(&self, keys: &[FactKey]) -> Result<Vec<Option<Vec<u8>>>> {
        let mut out = self.ours.get_many(keys)?;
        let (at, rest): (Vec<usize>, Vec<FactKey>) = keys.iter().enumerate().filter(|(i, _)| out[*i].is_none()).map(|(i, k)| (i, *k)).unzip();
        if !rest.is_empty() { for (i, v) in at.into_iter().zip(self.theirs.get_many(&rest)?) { out[i] = v; } }
        Ok(out)
    }
    fn put_many(&self, items: &[(FactKey, Vec<u8>)]) -> Result<()> { self.ours.put_many(items) }
    fn meta(&self, name: &str) -> Result<Option<Vec<u8>>> { self.ours.meta(name) }
    fn set_meta(&self, items: &[(&str, &[u8])]) -> Result<()> { self.ours.set_meta(items) }
    fn retain(&self, keep: &dyn Fn(&FactKey) -> bool) -> Result<usize> { self.ours.retain(keep) }
}
/// No analysis searches by words, so no index is made for that.
struct NoSearch;
impl TextIndex for NoSearch {
    fn fill(&self, docs: &mut dyn Iterator<Item = Vec<TextDoc>>) -> Result<()> { docs.for_each(drop); Ok(()) }
    fn update(&self, _: &[NodeId], _: &[TextDoc]) -> Result<()> { Ok(()) }
    fn search(&self, _: &str, _: &[NodeKind], _: usize) -> Result<Vec<TextHit>> { Err(Error::Unsupported("search in an older version".into())) }
    fn clear(&self) -> Result<()> { Ok(()) }
}

/// The history as it was when `rev` was the newest commit, with its files as the
/// ones that are there now.
struct UpTo { vcs: Arc<dyn Vcs>, rev: String }
impl UpTo {
    fn at<'a>(&'a self, rev: &'a str) -> &'a str { if rev == "HEAD" { &self.rev } else { rev } }
}
impl Vcs for UpTo {
    fn head(&self) -> Result<Option<String>> { Ok(Some(self.rev.clone())) }
    fn cut_off(&self) -> bool { self.vcs.cut_off() }
    fn position(&self, rev: &str) -> Result<i64> { self.vcs.position(self.at(rev)) }
    fn history(&self, rev: &str, limit: usize) -> Result<Vec<CommitChanges>> { self.vcs.history(self.at(rev), limit) }
    fn commits(&self, rev: &str, limit: usize) -> Result<Vec<CommitChanges>> { self.vcs.commits(self.at(rev), limit) }
    fn file_history(&self, _: &str, _: usize) -> Result<Vec<CommitChanges>> { Err(Error::Unsupported("the history of one file in an older version".into())) }
    fn files_at(&self, rev: &str) -> Result<Vec<(String, BlobId)>> { self.vcs.files_at(self.at(rev)) }
    fn diff(&self, from: &str, to: Option<&str>) -> Result<Vec<FileChange>> { self.vcs.diff(self.at(from), Some(self.at(to.unwrap_or("HEAD")))) }
    fn hunks(&self, from: &str, to: Option<&str>) -> Result<Vec<Hunk>> { self.vcs.hunks(self.at(from), Some(self.at(to.unwrap_or("HEAD")))) }
    fn line_history(&self, rev: &str, limit: usize) -> Result<Vec<Vec<LineCount>>> { self.vcs.line_history(self.at(rev), limit) }
    fn merge_base(&self, a: &str, b: &str) -> Result<String> { self.vcs.merge_base(self.at(a), self.at(b)) }
    fn blobs(&self, ids: &[BlobId]) -> Result<Vec<Option<Vec<u8>>>> { self.vcs.blobs(ids) }
    fn blame(&self, rev: Option<&str>, path: &str, lines: &[(u32, u32)], mainline: bool) -> Result<Vec<BlameLine>> { self.vcs.blame(Some(self.at(rev.unwrap_or("HEAD"))), path, lines, mainline) }
}

struct Beside { project: Aperture, works: Arc<Works>, _files: tempfile::TempDir }
impl Opened for Beside {
    fn ask(&self, work: Work) -> Result<()> {
        let n = { let mut w = self.works.waiting.lock().unwrap(); w.0 += 1; let n = w.0; w.1.insert(n, work); n };
        self.project.analyze(DOOR, serde_json::json!({ "work": n }).as_object().expect("an object")).map(|_| ())
    }
}
pub(crate) fn open(files: OtherFiles, config: &Config, facts: Arc<dyn FactStore>, history: Option<(Arc<dyn Vcs>, &str)>) -> Result<Arc<dyn Opened>> {
    let d = tempfile::tempdir()?;
    for (p, t) in files { let p = d.path().join(p); if let Some(up) = p.parent() { std::fs::create_dir_all(up)?; } std::fs::write(p, t)?; }
    let works = Arc::new(Works::default());
    let mut m = modules();
    m.analyses.push(Arc::new(Door(works.clone())));
    // All that decides how code is read and judged is as it is in the
    // project. What other programs bring stays there.
    let mut config = Config { store: Default::default(), plugins: vec![], indexers: vec![], reports: vec![], coverage: vec![], ..config.clone() };
    let ours: Vec<String> = m.analyses.iter().map(|a| a.manifest().id).chain(config.compose.keys().cloned()).chain(config.checks.iter().map(|c| c.id.clone())).collect();
    config.defaults.retain(|id, _| ours.contains(id));
    let mut stores = memory_stores(d.path());
    stores.facts = Arc::new(Shared { ours: stores.facts, theirs: facts });
    stores.text = Arc::new(NoSearch);
    stores.vcs = history.map(|(vcs, rev)| Arc::new(UpTo { vcs, rev: rev.into() }) as _);
    let project = Aperture::assemble(d.path(), config, m, stores, true)?;
    project.refresh()?;
    Ok(Arc::new(Beside { project, works, _files: d }))
}
