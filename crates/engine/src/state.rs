//! What is indexed, and how it is brought up to date.

use crate::facts::{Outline, key_of};
use crate::project;
use crate::resolve::{Project, symbol_ids};
use crate::{Engine, walk::{self, Seen}};
use aperture_model::*;
use aperture_store_api::*;
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Bump when row construction changes in a way that needs a rebuild.
const SCHEMA: u32 = 14;
/// Bump when stored view facts change shape.
const VIEWS: &str = "3";
pub(crate) const FILE: Limit = Limit::new("file_kb", 3_072, "Size of a file that is read as code; a larger one is only listed.").within(1, 1_000_000).indexed();

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Stamp { pub path: String, pub size: u64, pub mtime: i64, pub blob: BlobId, pub key: Option<u64> }

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Saved {
    pub schema: u64,
    pub indexed_at: i64,
    pub generation: u64,
    pub files: Vec<Stamp>,
    /// Files that import resolution read, such as tsconfig.json.
    pub configs: Vec<String>,
    /// What external views described, as `(blob, view_key)`.
    pub views: Vec<(BlobId, u64)>,
    /// The last version of each path that a view described, sorted.
    pub viewed: Vec<(String, u64, BlobId)>,
}

#[derive(Default)]
pub(crate) struct State {
    pub saved: Saved,
    /// A previous update did not finish: stores may disagree.
    pub dirty: bool,
    /// Present once facts are in memory.
    pub live: Option<Live>,
    pub watch: Watch,
}
/// What the stores still have to be told.
#[derive(Default)]
pub(crate) struct Pending {
    graph: GraphDelta,
    text_remove: FxHashSet<NodeId>,
    text_add: FxHashMap<NodeId, TextDoc>,
    /// The manifest is behind too.
    waiting: bool,
}
/// Part of the memory for rows on their way into the stores, and what one
/// takes up in all the places where it can be on that way.
const ROWS: u64 = 30;
const ROW: usize = 1_000;
/// Bytes of text that are kept from looking for changes to parsing.
const TEXTS: u64 = 16 << 20;
/// Beyond this much, write at once rather than hold it in memory.
pub(crate) const HOLD: Limit = Limit::new("held_rows", 20_000, "Changes to the graph that wait in memory for a pause in the edits; with more they are written at once.").within(0, 100_000_000);
/// When the watcher's word may replace a full walk.
#[derive(Default)]
pub(crate) struct Watch {
    /// The files are exactly `saved.files` plus what the watcher reports next.
    settled: bool,
    walked: Option<Instant>,
    took: Duration,
    /// What it reported to someone who could not act on it.
    left: Vec<String>,
}
/// Ignore rules outside the project can change unseen, so look now and then.
pub(crate) const WALK_ANYWAY: Limit = Limit::new("walk_seconds", 60, "How long to go by what the file watcher says before the project is walked all the same.").within(0, 1_000_000);

pub(crate) struct Live { pub project: Arc<Project> }

#[derive(Clone, Debug, Default, Serialize)]
pub struct IndexStats {
    pub files: usize,
    pub changed: usize,
    pub removed: usize,
    pub parsed: usize,
    pub cached: usize,
    pub resolved: usize,
    pub nodes_written: usize,
    pub edges_written: usize,
    pub rebuilt: bool,
    pub ms: u64,
    pub phases: Vec<(&'static str, u64)>,
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct Coverage {
    pub view: String,
    pub documents: usize,
    /// Described in an earlier version; unchanged parts still count.
    pub changed_since: usize,
    pub of: usize,
}

impl State {
    pub fn load(f: &dyn FactStore) -> Result<Self> {
        let saved = f.meta("manifest")?.and_then(|b| postcard::from_bytes(&b).ok()).unwrap_or_default();
        Ok(State { saved, dirty: f.meta("dirty")?.is_some_and(|d| d == b"1"), live: None, watch: Default::default() })
    }
}

/// The path belongs to it: files with the same text still define different symbols.
fn view_key(v: ViewId, path: &str) -> u64 { stable_hash_parts(&["view", v.as_str(), VIEWS, path]) }

/// Move what a view said about `old` to `new`, another version of the same
/// file. Definitions are found again by identity. Everything else is kept only
/// inside definitions whose code is the same.
fn carry(path: &str, old: &FileFacts, new: &FileFacts, v: &IndexedFacts) -> IndexedFacts {
    let (a, b) = (symbol_ids(path, &Outline::of(old)), symbol_ids(path, &Outline::of(new)));
    let now: FxHashMap<NodeId, usize> = b.iter().enumerate().map(|(i, x)| (*x, i)).collect();
    let pair = |i: usize| now.get(&a[i]).map(|j| (&old.defs[i], &new.defs[*j]));
    // Where unchanged definitions were, and how far they moved.
    let mut same: Vec<(Span, i64)> = (0..old.defs.len()).filter_map(pair)
        .filter(|(o, n)| o.ast_hash == n.ast_hash && o.span.end - o.span.start == n.span.end - n.span.start && o.name_span.start - o.span.start == n.name_span.start - n.span.start)
        .map(|(o, n)| (o.span, n.span.start as i64 - o.span.start as i64)).collect();
    same.sort_by_key(|s| s.0);
    // Outermost only: they are disjoint, so one search finds the right one.
    let mut top: Vec<(Span, i64)> = vec![];
    for s in same { if top.last().is_none_or(|t| !t.0.contains(&s.0)) { top.push(s); } }
    let defs: FxHashMap<Span, Span> = (0..old.defs.len()).filter_map(pair).map(|(o, n)| (o.name_span, n.name_span)).collect();
    let occurrences = v.occurrences.iter().filter_map(|o| {
        let shift = || { let t = top[..top.partition_point(|t| t.0.start <= o.span.start)].last().filter(|t| t.0.contains(&o.span))?; Some(Span { start: (o.span.start as i64 + t.1) as u32, end: (o.span.end as i64 + t.1) as u32 }) };
        // A module that is the whole file still is.
        let whole = || (o.is_definition && o.span.start == 0 && o.span.end + 1 >= old.bytes).then_some(Span { start: 0, end: new.bytes });
        let span = if o.is_definition { defs.get(&o.span).copied().or_else(whole).or_else(shift) } else { shift() }?;
        Some(IndexedOccurrence { span, ..o.clone() })
    }).collect();
    IndexedFacts { occurrences, carried: true, ..v.clone() }
}

/// Nanoseconds since 1970.
pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i64)
}

impl Engine {
    /// The size in bytes up to which a file is read.
    fn largest(&self) -> u64 { self.config.limits.of(&FILE) << 10 }
    fn schema(&self) -> u64 {
        let mut h = StableHasher::default();
        h.write_u64(SCHEMA as u64);
        for l in &self.modules.languages { h.write(l.id().as_bytes()); h.write_u64(l.version() as u64); }
        for s in &self.modules.syntax { h.write(s.id().as_bytes()); h.write_u64(s.version() as u64); }
        for l in &self.modules.limits { let v = self.config.limits.of(l); if l.indexed && v != l.default { h.write(l.name.as_bytes()); h.write_u64(v); } }
        h.finish()
    }
    /// Cache key for a path's extractor. The file name's suffix is included
    /// because it selects the grammar and marks generated files.
    pub fn extractor(&self, path: &str) -> Option<u64> {
        let l = self.language(path)?;
        let name = path.rsplit('/').next().unwrap_or(path);
        let suffix = name.find('.').map_or("", |i| &name[i..]);
        let limits: String = self.modules.limits.iter().filter(|l| l.indexed && self.config.limits.of(l) != l.default).map(|l| format!("{}={};", l.name, self.config.limits.of(l))).collect();
        let reader = self.reader(&**l);
        Some(key_of(reader, stable_hash_parts(&[&reader.to_string(), &limits, suffix])))
    }
    /// What reads files of this language: other languages may change without it.
    pub(crate) fn reader(&self, l: &dyn aperture_module_api::LanguageModule) -> u64 {
        let mut h = StableHasher::default();
        h.write_u64(SCHEMA as u64);
        h.write(l.id().as_bytes());
        h.write_u64(l.version() as u64);
        for s in &self.modules.syntax { h.write(s.id().as_bytes()); h.write_u64(s.version() as u64); }
        h.finish()
    }
    pub(crate) fn extract(&self, path: &str, src: &str) -> Option<FileFacts> {
        let _trace = tracing::info_span!("read a file").entered();
        let l = self.language(path)?;
        let tree = l.parse(path, src)?;
        let mut f = l.extract(path, src, &tree, &self.config.limits);
        for s in &self.modules.syntax { s.visit(src, &tree, l.vocabulary(), &self.config.limits, &mut f); }
        Some(f)
    }

    /// Bring the index up to date with the working tree. Cheap when nothing
    /// changed: one directory walk.
    pub fn refresh(&self) -> Result<IndexStats> { self.refresh_with(&Progress::default()) }
    /// It says how far it is, but does not stop: half an index helps nobody,
    /// and the next one who asks needs it too.
    pub fn refresh_with(&self, watch: &Progress) -> Result<IndexStats> { self.update(false, &[], watch) }
    /// The same if the index is up to date already, and `None` if not. This
    /// changes nothing that others may be reading.
    pub fn refreshed(&self, watch: &Progress) -> Result<Option<IndexStats>> { self.renew(false, &[], watch, false) }
    /// Rebuild every store from the fact cache.
    pub fn rebuild(&self) -> Result<IndexStats> { self.update(true, &[], &Progress::default()) }

    /// `reviewed` files did not change, but what a view says about them did.
    fn update(&self, force: bool, reviewed: &[String], watch: &Progress) -> Result<IndexStats> { Ok(self.renew(force, reviewed, watch, true)?.expect("it may write")) }
    /// Without `write` it gives up as soon as something has changed.
    fn renew(&self, force: bool, reviewed: &[String], watch: &Progress, write: bool) -> Result<Option<IndexStats>> {
        let mut _step = watch.step("look for changed files", 0);
        let t0 = Instant::now();
        let mut last = t0;
        let mut st = IndexStats::default();
        let mut state = self.state.write().unwrap();
        let schema = self.schema();
        let fresh = force || state.dirty || state.saved.schema != schema;
        if fresh && !write { return Ok(None); }
        let started = now();
        // Taken before looking at any file: later changes are reported again.
        let w = &mut state.watch;
        let usable = std::mem::take(&mut w.settled) && !fresh && reviewed.is_empty() && w.walked.is_some_and(|t| t.elapsed() < Duration::from_secs(self.config.limits.of(&WALK_ANYWAY)));
        let touched = self.watcher.get().filter(|x| usable && x.beats(w.took)).and_then(|w| w.changes())
            .map(|mut t| { t.append(&mut state.watch.left); t })
            .filter(|t| !t.iter().any(|p| matches!(p.rsplit('/').next(), Some(".gitignore" | ".ignore"))));
        if touched.as_ref().is_some_and(|t| t.is_empty()) {
            state.watch.settled = true;
            st.files = state.saved.files.len();
            st.ms = t0.elapsed().as_millis() as u64;
            return Ok(Some(st));
        }
        let told = touched.clone();
        let seen = match &touched {
            Some(t) => {
                let mut v: Vec<Seen> = state.saved.files.iter().filter(|f| !t.iter().any(|p| walk::within(&f.path, p))).map(|f| Seen { path: f.path.clone(), size: f.size, mtime: f.mtime }).collect();
                v.extend(self.walk_some(t)?);
                v.sort_by(|a, b| a.path.cmp(&b.path));
                v
            }
            None => {
                // What came before this walk is seen by it.
                if let Some(w) = self.watcher.get() { w.changes(); }
                state.watch.left.clear();
                let t = Instant::now();
                let v = self.walk_all()?;
                (state.watch.walked, state.watch.took) = (Some(t), t.elapsed());
                v
            }
        };
        // Touched files are read even if size and time look the same.
        let touched: FxHashSet<String> = touched.into_iter().flatten().collect();
        let mut lap = |st: &mut IndexStats, n: &'static str| { tracing::info!(done = n); st.phases.push((n, last.elapsed().as_millis() as u64)); last = Instant::now(); };
        lap(&mut st, "walk");

        let old: FxHashMap<&str, &Stamp> = state.saved.files.iter().map(|s| (s.path.as_str(), s)).collect();
        // A file written in the same instant as the last index may have changed
        // without a new timestamp, so recent files are hashed again.
        let safe = state.saved.indexed_at - 2_000_000_000;
        let same = |s: &Seen| old.get(s.path.as_str()).filter(|o| o.size == s.size && o.mtime == s.mtime && s.mtime < safe).map(|o| {
            let mut o = (*o).clone();
            // The file is the same, but it may be read differently now.
            if fresh && o.key.is_some() { o.key = self.extractor(&o.path); }
            o
        });
        let largest = self.largest();
        let held = std::sync::atomic::AtomicU64::new(0);
        let hashed: Vec<Option<(Stamp, Option<Vec<u8>>)>> = seen.par_iter().map(|s| {
            if !touched.contains(&s.path) && let Some(o) = same(s) { return Some((o, None)); }
            // Deleted between the walk and now: treat as absent.
            let big = s.size > largest;
            let mut bytes = if big { None } else { Some(std::fs::read(self.root.join(&s.path)).ok()?) };
            let blob = match &bytes { Some(b) => BlobId::of(b), None => unread(s.size, s.mtime) };
            let key = if big { None } else { self.extractor(&s.path) };
            // A few are kept for the parser; it can read the others again.
            if key.is_none() || held.fetch_add(s.size, Ordering::Relaxed) > TEXTS { bytes = None; }
            Some((Stamp { path: s.path.clone(), size: s.size, mtime: s.mtime, blob, key }, bytes))
        }).collect();
        let items: Vec<(Stamp, Option<Vec<u8>>)> = hashed.into_iter().flatten().collect();
        lap(&mut st, "hash");
        st.files = items.len();
        let names: FxHashSet<&str> = items.iter().map(|i| i.0.path.as_str()).collect();
        let removed: Vec<String> = state.saved.files.iter().filter(|s| !names.contains(s.path.as_str())).map(|s| s.path.clone()).collect();
        let again: FxHashSet<&str> = reviewed.iter().map(|r| r.as_str()).collect();
        let changed: Vec<String> = items.iter().filter(|(s, _)| old.get(s.path.as_str()).is_none_or(|o| o.blob != s.blob) || again.contains(s.path.as_str())).map(|(s, _)| s.path.clone()).collect();
        let added = changed.iter().any(|p| !old.contains_key(p.as_str()));
        st.removed = removed.len();
        st.changed = changed.len();
        let stamps: Vec<Stamp> = items.iter().map(|i| i.0.clone()).collect();
        if !fresh && removed.is_empty() && changed.is_empty() {
            // Timestamps alone moved. Remember them, but write them down only
            // when that spares the next process real work: saving flushes the
            // drive, and hashing a few files again does not matter.
            let moved = stamps.iter().zip(&state.saved.files).filter(|(a, b)| a.mtime != b.mtime || a.mtime >= safe).count();
            if moved > 0 {
                state.saved.files = stamps;
                state.saved.indexed_at = started;
                if moved > 500 && !self.pending.lock().unwrap().waiting { self.save(&state.saved, false)?; }
            }
            state.watch.settled = true;
            st.ms = t0.elapsed().as_millis() as u64;
            return Ok(Some(st));
        }
        if !write {
            if let Some(t) = told { (state.watch.left, state.watch.settled) = (t, true); }
            return Ok(None);
        }

        let config_changed = changed.iter().chain(&removed).any(|p| {
            let n = p.rsplit('/').next().unwrap_or(p);
            state.saved.configs.binary_search(p).is_ok() || self.modules.languages.iter().any(|l| l.config_files().contains(&n))
        });
        // What the stores hold is worked out from the previous facts. After a
        // restart that also needs the previous configuration, which is gone.
        let first = state.saved.files.is_empty();
        let mut fresh = fresh || first || config_changed && state.live.is_none();
        if state.live.is_none() && !fresh {
            match self.load_project(&state.saved)? {
                Some(p) => state.live = Some(Live { project: Arc::new(p) }),
                None => fresh = true,
            }
            lap(&mut st, "load");
        }

        // Extract what the cache does not have.
        let need: Vec<usize> = (0..items.len()).filter(|i| items[*i].0.key.is_some()).collect();
        let prior: FxHashMap<(BlobId, u64), Arc<Outline>> = state.live.iter().flat_map(|l| l.project.files.iter()).filter_map(|f| Some(((f.blob, f.key?), f.facts.clone()?))).collect();
        let mut missing: Vec<usize> = need.iter().copied().filter(|i| !prior.contains_key(&(items[*i].0.blob, items[*i].0.key.unwrap()))).collect();
        // Large files first, so none is left running alone at the end.
        missing.sort_by_key(|i| std::cmp::Reverse(items[*i].0.size));
        let keys: Vec<FactKey> = missing.iter().map(|i| FactKey { blob: items[*i].0.blob, extractor: items[*i].0.key.unwrap() }).collect();
        let mut found = { let _trace = tracing::info_span!("fetch outlines").entered(); self.outlines(&keys)? };
        // What was made goes to the cache and is not kept, so that parsing
        // takes the same memory for any number of files.
        let unknown: Vec<usize> = (0..keys.len()).filter(|n| found[*n].is_none()).collect();
        let read_files = watch.step("index files (new or changed ones; they are kept for next time)", unknown.len());
        let made: Vec<Option<usize>> = self.writing(|put| unknown.par_iter().with_max_len(1).map(|n| {
            read_files.next();
            let (s, bytes) = &items[missing[*n]];
            let read;
            let bytes = match bytes { Some(b) => b, None => match std::fs::read(self.root.join(&s.path)) { Ok(b) if BlobId::of(&b) == s.blob => { read = b; &read } _ => return None } };
            let f = self.extract(&s.path, std::str::from_utf8(bytes).ok()?)?;
            put(self.put(keys[*n], &f).ok()?);
            Some(*n)
        }).collect())?;
        let made: Vec<usize> = made.into_iter().flatten().collect();
        for (n, o) in made.iter().zip(self.outlines(&made.iter().map(|n| keys[*n]).collect::<Vec<_>>())?) { found[*n] = o; }
        (st.parsed, st.cached) = (made.len(), keys.len() - made.len());
        let facts: FxHashMap<usize, Arc<Outline>> = missing.iter().copied().zip(found).filter_map(|(i, o)| Some((i, o?))).collect();
        drop(read_files);
        lap(&mut st, "parse");
        _step = watch.step("find what names mean across files", 0);

        let get = |i: usize| facts.get(&i).or_else(|| stamps[i].key.and_then(|k| prior.get(&(stamps[i].blob, k)))).cloned();
        let edited: FxHashSet<&str> = changed.iter().map(String::as_str).collect();
        let held = state.live.as_ref().filter(|_| !fresh).map(|l| l.project.clone());
        let keep = |s: &Stamp| held.as_ref().filter(|_| !edited.contains(s.path.as_str())).and_then(|p| p.file(&s.path)).map(|f| f.views.clone());
        let mut views = self.load_views(&state.saved, &stamps, &keep)?;
        drop(held);
        let input = stamps.iter().enumerate().map(|(i, s)| (s.clone(), get(i), std::mem::take(&mut views[i]))).collect();
        // Declaring a module elsewhere moves what `super` means in its file.
        let modules = |f: Option<&Outline>| -> Vec<(String, Vec<ImportedName>)> { f.into_iter().flat_map(|f| f.imports()).filter(|i| i.mechanism() == ImportMechanism::Mod).map(|i| i.fact()).map(|i| (i.specifier, i.names)).collect() };
        let regrouped = || state.live.as_ref().is_some_and(|l| items.iter().enumerate().filter(|(_, (s, _))| edited.contains(s.path.as_str()))
            .any(|(i, (s, _))| modules(facts.get(&i).map(|f| &**f)) != modules(l.project.file(&s.path).and_then(|f| f.facts.as_deref()))));
        let structural = added || !removed.is_empty() || config_changed || regrouped();
        let prev = state.live.take().filter(|_| !fresh).map(|l| l.project);
        let project = { let _trace = tracing::info_span!("resolve").entered(); Project::new(self, input, prev.as_deref(), structural) };
        let dirty: Vec<usize> = match &prev { Some(p) => project.dirty(p, &changed, &removed), None => (0..project.files.len()).collect() };
        st.resolved = dirty.len();
        // The first time all rows are made while they are written.
        let rows = if prev.is_some() { project.rows(self, &dirty)? } else { vec![] };
        let delta = prev.as_ref().map(|p| Ok::<_, Error>({
            let had: Vec<usize> = dirty.iter().map(|i| project.files[*i].path.as_str()).chain(removed.iter().map(|r| r.as_str())).filter_map(|x| p.file_index(x)).map(|i| i as usize).collect();
            project::diff(p, &project, p.rows(self, &had)?, &rows, &removed)
        })).transpose()?;
        lap(&mut st, "resolve");
        // Changing a row in place costs about 80 times as much as loading it.
        let total: usize = project.files.iter().filter_map(|f| f.facts.as_ref()).map(|f| f.rows()).sum();
        let bulk = delta.as_ref().is_none_or(|d| { let n = d.0.add_edges.len() + d.0.upsert_nodes.len(); n > 5_000 && n * 80 > total });
        let saved = Saved { schema, indexed_at: started, generation: state.saved.generation + 1, files: stamps, configs: project.configs.clone(), views: std::mem::take(&mut state.saved.views), viewed: std::mem::take(&mut state.saved.viewed) };
        let mut pending = self.pending.lock().unwrap();
        if let Some((delta, text_remove, text_add)) = delta.filter(|_| !bulk) {
            st.nodes_written = delta.upsert_nodes.len() + delta.remove_nodes.len();
            st.edges_written = delta.add_edges.len();
            let patched = {
                let mut g = self.graph.lock().unwrap();
                let epoch = self.epoch.fetch_add(1, Ordering::SeqCst) + 1;
                if self.track_files.load(Ordering::SeqCst) {
                    *self.file_changes.lock().unwrap() = g.as_ref().and_then(|g| crate::file_epoch::changes(g, &delta, epoch, self.config.limits.share(1)));
                }
                // Someone still reads the old graph: they keep it, and the
                // next question loads the new one.
                let mine = g.as_mut().and_then(Arc::get_mut).map(|g| g.apply(&delta)).is_some();
                if !mine { *g = None; }
                mine
            };
            pending.graph.then(delta);
            for i in text_remove { pending.text_add.remove(&i); pending.text_remove.insert(i); }
            for d in text_add { pending.text_add.insert(d.id, d); }
            pending.waiting = true;
            lap(&mut st, "patch");
            let size = pending.graph.add_edges.len() + pending.graph.upsert_nodes.len();
            state.saved = saved;
            state.live = Some(Live { project: Arc::new(project) });
            if !(patched && size < self.config.limits.size(&HOLD) && self.resident.load(Ordering::SeqCst)) {
                state.dirty = true;
                self.write_out(&mut pending, &state.saved, &mut |n| lap(&mut st, n))?;
                state.dirty = false;
            }
            state.watch.settled = true;
            st.ms = t0.elapsed().as_millis() as u64;
            return Ok(Some(st));
        }
        *pending = Pending::default();
        drop(pending);
        // From here until the manifest is saved the stores may disagree; a
        // crash in between leaves this flag set and forces a rebuild.
        self.stores.facts.set_meta(&[("dirty", b"1")])?;
        self.invalidate();
        state.dirty = true;
        drop(rows);
        self.load_all(&project, &mut st)?;
        state.saved = saved;
        self.save(&state.saved, true)?;
        state.dirty = false;
        state.watch.settled = true;
        state.live = Some(Live { project: Arc::new(project) });
        self.invalidate();
        drop(state);
        // A rebuilt text index has only code yet.
        for t in &self.modules.texts { self.stores.text.update(&[], &t.documents(self)?)?; }
        self.stores.facts.set_meta(&[("dirty", b"0")])?;
        let state = self.state.read().unwrap();
        let kept = state.saved.views.iter().map(|v| v.1).chain(state.saved.viewed.iter().map(|v| v.1)).collect();
        drop(state);
        self.drop_superseded(&kept)?;
        lap(&mut st, "save");
        st.ms = t0.elapsed().as_millis() as u64;
        Ok(Some(st))
    }

    /// Bring the stores up to date with the graph in memory.
    pub fn settle(&self) -> Result<()> {
        let state = self.state.read().unwrap();
        let mut p = self.pending.lock().unwrap();
        if !p.waiting { return Ok(()); }
        self.write_out(&mut p, &state.saved, &mut |_| {})
    }
    /// Bring only the text index up to date, which is much quicker.
    pub(crate) fn settle_text(&self) -> Result<()> {
        let _state = self.state.read().unwrap();
        let mut p = self.pending.lock().unwrap();
        if p.text_add.is_empty() && p.text_remove.is_empty() { return Ok(()); }
        // The text is now ahead of the graph and the manifest.
        self.stores.facts.set_meta(&[("dirty", b"1")])?;
        self.write_text(&mut p)
    }
    fn write_text(&self, p: &mut Pending) -> Result<()> {
        if p.text_add.is_empty() && p.text_remove.is_empty() { return Ok(()); }
        self.stores.text.update(&p.text_remove.iter().copied().collect::<Vec<_>>(), &p.text_add.values().cloned().collect::<Vec<_>>())?;
        (p.text_remove, p.text_add) = Default::default();
        Ok(())
    }
    /// Until the manifest is saved the stores may disagree; a crash in between
    /// leaves the flag set and forces a rebuild. On an error everything not
    /// yet written stays pending, and writing it twice does no harm.
    fn write_out(&self, p: &mut Pending, saved: &Saved, lap: &mut dyn FnMut(&'static str)) -> Result<()> {
        self.stores.facts.set_meta(&[("dirty", b"1")])?;
        if !p.graph.is_empty() { self.stores.graph.apply(&p.graph)?; p.graph = GraphDelta::default(); }
        lap("graph");
        self.write_text(p)?;
        lap("text");
        self.save(saved, false)?;
        p.waiting = false;
        lap("save");
        Ok(())
    }

    /// Write the whole project into the stores. Rows are made a part at a
    /// time, by all cores, while both stores take what is ready; no more than
    /// a few parts are in memory at once.
    fn load_all(&self, project: &Project, st: &mut IndexStats) -> Result<()> {
        st.rebuilt = true;
        let mut order: Vec<usize> = (0..project.files.len()).collect();
        order.sort_unstable_by(|a, b| project.files[*a].path.cmp(&project.files[*b].path));
        let (graph, graph_in) = std::sync::mpsc::sync_channel::<Batch>(2);
        let (text, text_in) = std::sync::mpsc::sync_channel::<Batch>(2);
        let mut failed = None;
        let (g, t) = std::thread::scope(|s| {
            let t0 = Instant::now();
            let took = move || t0.elapsed().as_millis() as u64;
            let graph_store = s.spawn(move || self.stores.graph.fill(&mut graph_in.into_iter()).map(|_| took()));
            let text_store = s.spawn(move || {
                self.stores.text.fill(&mut text_in.into_iter().map(|b| b.par_iter().flat_map_iter(|f| &f.nodes).filter_map(project::text_doc).collect()))?;
                Ok::<_, Error>(took())
            });
            let mut send = |rows: Vec<FileRows>| {
                st.nodes_written += rows.iter().map(|r| r.nodes.len()).sum::<usize>();
                st.edges_written += rows.iter().map(|r| r.edges.len()).sum::<usize>();
                let b = Batch::new(rows);
                // Whoever has failed takes no more, and says why below.
                graph.send(b.clone()).is_ok() & text.send(b).is_ok()
            };
            let mut on = send(vec![FileRows { nodes: project.package_nodes(), ..Default::default() }]);
            // Parts of about the same number of rows.
            let size = |i: usize| project.files[i].facts.as_ref().map_or(1, |f| f.rows());
            let part = (self.config.limits.share(ROWS) / ROW).min(300_000);
            let mut rest = &order[..];
            while on && !rest.is_empty() {
                let mut sum = 0;
                let n = rest.iter().take_while(|i| { let more = sum < part; sum += size(**i); more }).count();
                let rows = { let _trace = tracing::info_span!("make rows").entered(); project.rows(self, &rest[..n]) };
                let rows = match rows { Ok(r) => r, Err(e) => { failed = Some(e); break; } };
                let _trace = tracing::info_span!("wait for the stores").entered();
                on = send(rows);
                rest = &rest[n..];
            }
            drop((graph, text));
            (graph_store.join().expect("graph thread"), text_store.join().expect("text index thread"))
        });
        if let Some(e) = failed { return Err(e); }
        st.phases.push(("graph", g?));
        st.phases.push(("text", t?));
        Ok(())
    }
    fn save(&self, s: &Saved, dirty: bool) -> Result<()> {
        let b = postcard::to_allocvec(s).map_err(|e| Error::backend("manifest", e))?;
        self.stores.facts.set_meta(&[("manifest", &b), ("dirty", if dirty { b"1" } else { b"0" })])
    }
    /// What views say about each file, best view first. A file that changed
    /// since keeps what was said about the parts that did not.
    fn load_views(&self, saved: &Saved, files: &[Stamp], keep: &dyn Fn(&Stamp) -> Option<Vec<Arc<IndexedFacts>>>) -> Result<Vec<Vec<Arc<IndexedFacts>>>> {
        let mut out: Vec<Vec<Arc<IndexedFacts>>> = vec![vec![]; files.len()];
        if saved.views.is_empty() { return Ok(out); }
        let direct: FxHashSet<(BlobId, u64)> = saved.views.iter().copied().collect();
        // (file, view of this version or of an older one)
        let mut want: Vec<(usize, FactKey, bool)> = vec![];
        for (i, s) in files.iter().enumerate() {
            if let Some(v) = keep(s) { out[i] = v; continue; }
            for k in [ViewId::Scip, ViewId::StackGraphs].map(|v| view_key(v, &s.path)) {
                if direct.contains(&(s.blob, k)) { want.push((i, FactKey { blob: s.blob, extractor: k }, false)); }
                else if s.key.is_some() && let Ok(at) = saved.viewed.binary_search_by(|v| (v.0.as_str(), v.1).cmp(&(s.path.as_str(), k))) { want.push((i, FactKey { blob: saved.viewed[at].2, extractor: k }, true)); }
            }
        }
        let got = self.stores.facts.get_many(&want.iter().map(|w| w.1).collect::<Vec<_>>())?;
        let older: Vec<&(usize, FactKey, bool)> = want.iter().filter(|w| w.2).collect();
        let facts = |of: &dyn Fn(&(usize, FactKey, bool)) -> BlobId| self.facts(&older.iter().map(|w| FactKey { blob: of(w), extractor: files[w.0].key.unwrap() }).collect::<Vec<_>>());
        let (was, current) = (facts(&|w| w.1.blob)?, facts(&|w| files[w.0].blob)?);
        let was: FxHashMap<(usize, u64), Arc<FileFacts>> = older.iter().zip(was).filter_map(|(w, b)| Some(((w.0, w.1.extractor), b?))).collect();
        let current: FxHashMap<usize, Arc<FileFacts>> = older.iter().zip(current).filter_map(|(w, f)| Some((w.0, f?))).collect();
        let read: Vec<Option<Arc<IndexedFacts>>> = want.par_iter().zip(got).map(|(w, b)| {
            let v: IndexedFacts = postcard::from_bytes(&b?).ok()?;
            if !w.2 { return Some(Arc::new(v)); }
            Some(Arc::new(carry(&files[w.0].path, was.get(&(w.0, w.1.extractor))?, current.get(&w.0)?, &v)))
        }).collect();
        for (w, v) in want.iter().zip(read) { out[w.0].extend(v); }
        out.iter_mut().for_each(|v| v.sort_by_key(|f| std::cmp::Reverse(f.view)));
        Ok(out)
    }
    /// None if the cache no longer has all of it, or not in a form that this
    /// program reads; then the files have to be read again.
    fn load_project(&self, saved: &Saved) -> Result<Option<Project>> {
        let keys: Vec<(usize, FactKey)> = saved.files.iter().enumerate().filter_map(|(i, s)| Some((i, FactKey { blob: s.blob, extractor: s.key? }))).collect();
        let got = self.outlines(&keys.iter().map(|k| k.1).collect::<Vec<_>>())?;
        if got.iter().any(|o| o.is_none()) { return Ok(None); }
        let parsed: FxHashMap<usize, Arc<Outline>> = keys.iter().zip(got).filter_map(|(k, o)| Some((k.0, o?))).collect();
        let mut views = self.load_views(saved, &saved.files, &|_| None)?;
        Ok(Some(Project::new(self, saved.files.iter().enumerate().map(|(i, s)| (s.clone(), parsed.get(&i).cloned(), std::mem::take(&mut views[i]))).collect(), None, true)))
    }
    pub(crate) fn paths(&self) -> Vec<String> { self.state.read().unwrap().saved.files.iter().map(|f| f.path.clone()).collect() }
    pub(crate) fn code_paths(&self) -> Vec<String> { self.state.read().unwrap().saved.files.iter().filter(|f| f.key.is_some()).map(|f| f.path.clone()).collect() }
    /// One file's facts, without loading the others.
    pub(crate) fn facts_of(&self, path: &str) -> Option<Arc<FileFacts>> {
        let k = {
            let s = self.state.read().unwrap();
            let f = &s.saved.files[s.saved.files.binary_search_by(|f| f.path.as_str().cmp(path)).ok()?];
            FactKey { blob: f.blob, extractor: f.key? }
        };
        self.facts(&[k]).ok()?.pop()?
    }
    /// Load what the first edit needs, so that it does not have to wait.
    pub fn warm(&self) -> Result<()> {
        self.code_graph()?;
        let (project, generation) = {
            let s = self.state.read().unwrap();
            if s.live.is_some() || s.dirty || s.saved.files.is_empty() { return Ok(()); }
            // The next refresh reads the files again.
            let Some(p) = self.load_project(&s.saved)? else { return Ok(()) };
            (p, s.saved.generation)
        };
        let mut s = self.state.write().unwrap();
        if s.live.is_none() && s.saved.generation == generation { s.live = Some(Live { project: Arc::new(project) }); }
        Ok(())
    }

    /// Which version of each file is indexed now.
    pub fn versions(&self) -> FxHashMap<String, BlobId> { self.state.read().unwrap().saved.files.iter().map(|f| (f.path.clone(), f.blob)).collect() }
    /// Merge an external index. Documents that do not match the current source
    /// are rejected rather than misaligned. `made_from` are the versions that
    /// were there when the indexer started, if known. Its paths are below
    /// `prefix`, for an index made in a part of the project.
    pub fn import_view(&self, view: ViewId, bytes: &[u8], made_from: Option<&FxHashMap<String, BlobId>>, prefix: &str) -> Result<(usize, Vec<(String, String)>, IndexStats)> {
        let p = self.modules.views.iter().find(|v| v.view() == view).ok_or_else(|| Error::Unsupported(format!("view {}", view.as_str())))?;
        self.refresh()?;
        self.settle()?;
        let blobs = self.versions();
        let prefix = prefix.trim_matches('/');
        let below = |p: &str| if prefix.is_empty() { p.to_string() } else { format!("{prefix}/{p}") };
        let mut got = p.import(bytes, &|path| {
            let path = &below(path);
            let b = *blobs.get(path)?;
            if made_from.is_some_and(|m| m.get(path) != Some(&b)) { return None; }
            let s = std::fs::read_to_string(self.root.join(path)).ok()?;
            (BlobId::of(s.as_bytes()) == b).then(|| (Arc::from(s), b))
        })?;
        for d in &mut got.documents { d.path = below(&d.path); }
        for r in &mut got.rejected { r.0 = below(&r.0); }
        // Made in a part of the project? Then its paths fit below one directory.
        if got.documents.is_empty() && let Some((path, _)) = got.rejected.first() {
            let end = format!("/{path}");
            let mut fits: Vec<&str> = blobs.keys().filter_map(|k| k.strip_suffix(&end)).filter(|d| got.rejected.iter().take(50).filter(|r| blobs.contains_key(&format!("{d}/{}", r.0))).count() * 2 > got.rejected.len().min(50)).collect();
            fits.sort_by_key(|d| (d.len(), *d));
            if let Some(d) = fits.first() { return Err(Error::invalid(format!("none of its {} documents is in the project, but they are below {d}: import it with --prefix {d}", got.rejected.len()))); }
        }
        let puts: Vec<(FactKey, Vec<u8>)> = got.documents.iter().map(|d| Ok((FactKey { blob: d.blob, extractor: view_key(view, &d.path) }, postcard::to_allocvec(&d.facts).map_err(|e| Error::backend("view", e))?))).collect::<Result<_>>()?;
        let before = self.stores.facts.get_many(&puts.iter().map(|p| p.0).collect::<Vec<_>>())?;
        let known: FxHashSet<(BlobId, u64)> = self.state.read().unwrap().saved.views.iter().copied().collect();
        let reviewed: Vec<String> = got.documents.iter().zip(puts.iter().zip(&before)).filter(|(_, (p, b))| !known.contains(&(p.0.blob, p.0.extractor)) || b.as_ref() != Some(&p.1)).map(|(d, _)| d.path.clone()).collect();
        self.stores.facts.put_many(&puts)?;
        drop((puts, before));
        {
            let mut s = self.state.write().unwrap();
            // The update compares with what the stores hold now.
            if s.live.is_none() && !s.saved.files.is_empty() && !s.dirty { s.live = self.load_project(&s.saved)?.map(|p| Live { project: Arc::new(p) }); }
            let docs: FxHashMap<u64, (&str, BlobId)> = got.documents.iter().map(|d| (view_key(view, &d.path), (d.path.as_str(), d.blob))).collect();
            s.saved.views.extend(docs.iter().map(|(k, d)| (d.1, *k)));
            s.saved.views.sort();
            s.saved.views.dedup();
            s.saved.viewed.retain(|v| !docs.contains_key(&v.1));
            s.saved.viewed.extend(docs.into_iter().map(|(k, d)| (d.0.to_string(), k, d.1)));
            s.saved.viewed.sort();
            // Until the update is done, a crash means starting over.
            self.save(&s.saved, true)?;
            s.dirty = true;
        }
        let st = self.merge(&reviewed)?;
        Ok((got.documents.len(), got.rejected, st))
    }
    fn merge(&self, reviewed: &[String]) -> Result<IndexStats> {
        // This process knows better than a later one what the stores hold.
        self.state.write().unwrap().dirty = false;
        let st = self.update(false, reviewed, &Progress::default());
        let mut s = self.state.write().unwrap();
        match &st { Ok(_) if !self.pending.lock().unwrap().waiting => self.save(&s.saved, false)?, Ok(_) => {} Err(_) => s.dirty = true }
        st
    }
    /// Files that a view says nothing about, not even an earlier version.
    pub fn without_view(&self, view: ViewId) -> Vec<String> {
        let s = self.state.read().unwrap();
        s.saved.files.iter().filter(|f| f.key.is_some()).filter(|f| { let k = view_key(view, &f.path); s.saved.views.binary_search(&(f.blob, k)).is_err() && s.saved.viewed.binary_search_by(|x| (x.0.as_str(), x.1).cmp(&(f.path.as_str(), k))).is_err() }).map(|f| f.path.clone()).collect()
    }
    pub fn coverage(&self) -> Vec<Coverage> {
        let s = self.state.read().unwrap();
        let code: Vec<&Stamp> = s.saved.files.iter().filter(|f| f.key.is_some()).collect();
        let mut out = vec![Coverage { view: "syntax".into(), documents: code.len(), changed_since: 0, of: code.len() }];
        for v in [ViewId::Scip, ViewId::StackGraphs] {
            let (mut now, mut before) = (0, 0);
            for f in &code {
                let k = view_key(v, &f.path);
                if s.saved.views.binary_search(&(f.blob, k)).is_ok() { now += 1; } else if s.saved.viewed.binary_search_by(|x| (x.0.as_str(), x.1).cmp(&(f.path.as_str(), k))).is_ok() { before += 1; }
            }
            out.push(Coverage { view: v.as_str().into(), documents: now, changed_since: before, of: code.len() });
        }
        out
    }
    /// The text of a file, and whether the index is about it as it is now.
    pub fn source_now(&self, path: &str) -> Option<(String, bool)> {
        let text = self.text(path).ok()?;
        let s = self.state.read().unwrap();
        let at = s.saved.files.binary_search_by(|f| f.path.as_str().cmp(path)).ok().map(|i| &s.saved.files[i]);
        let same = at.is_some_and(|f| if f.size > self.largest() { f.blob == unread(f.size, f.mtime) && text.size == f.size } else { f.blob == text.blob() });
        Some((text.src.clone(), same))
    }
    pub fn generation(&self) -> u64 { self.state.read().unwrap().saved.generation }
    pub fn blob_of(&self, path: &str) -> Option<BlobId> {
        let s = self.state.read().unwrap();
        s.saved.files.binary_search_by(|f| f.path.as_str().cmp(path)).ok().map(|i| s.saved.files[i].blob)
    }
}
/// What stands for the content of a file that is too large to read.
fn unread(size: u64, mtime: i64) -> BlobId { BlobId::of(format!("{size}:{mtime}").as_bytes()) }
