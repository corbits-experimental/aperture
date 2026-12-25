//! Keeps precise indexes fresh in the background.
//!
//! Compilers take seconds to minutes, so questions never wait for them: until
//! a new index arrives, answers use the last one where code is unchanged and
//! names elsewhere.

use crate::Service;
use aperture_lib::fronts;
use aperture_lib::model::*;
use aperture_lib::module_api::Indexer;
use aperture_lib::sidecar;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, Serialize)]
pub struct Status {
    pub indexer: String,
    /// waiting, running, fresh, stale, failed or not_installed
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub took_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub documents: Option<usize>,
    /// Documents that did not match the files.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rejected: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Files it could describe and did not: answers about them rest on names.
    #[serde(skip_serializing_if = "Skipped::none")]
    pub skipped: Skipped,
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct Skipped {
    pub files: usize,
    /// The directories with most of them.
    pub most_in: Vec<String>,
}
impl Skipped {
    fn none(&self) -> bool { self.files == 0 }
    pub(crate) fn of(paths: &[&str]) -> Skipped {
        let mut by: BTreeMap<String, usize> = BTreeMap::new();
        for p in paths { *by.entry(p.split('/').rev().skip(1).collect::<Vec<_>>().into_iter().rev().take(2).collect::<Vec<_>>().join("/")).or_default() += 1; }
        let mut v: Vec<(String, usize)> = by.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        Skipped { files: paths.len(), most_in: v.into_iter().take(5).map(|(d, n)| format!("{} ({n})", if d.is_empty() { "." } else { &d })).collect() }
    }
}
#[derive(Default)]
struct Job { status: Status, ended: Option<Instant>, took: Duration, tried: Option<String>, failed: bool }
#[derive(Default)]
pub(crate) struct Precise { jobs: Mutex<BTreeMap<String, Job>>, turn: Mutex<()>, stop: Progress }

impl Precise {
    pub fn stop(&self) { self.stop.stop(); }
}

impl Service {
    fn applicable(&self) -> Vec<Arc<dyn Indexer>> { self.aperture.modules().indexers.iter().filter(|i| i.applies(self.aperture.root())).cloned().collect() }
    fn done_file(&self) -> Result<PathBuf> { Ok(self.aperture.index_dir()?.join("precise.json")) }
    /// What each indexer last described, across restarts.
    fn done(&self) -> BTreeMap<String, String> { self.done_file().ok().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
    /// Identifies the exact files an indexer would read now.
    fn state_of(&self, i: &dyn Indexer) -> Option<String> {
        let mut v: Vec<(String, BlobId)> = self.aperture.versions().into_iter().filter(|(p, _)| i.covers(p)).collect();
        if v.is_empty() { return None; }
        v.sort();
        Some(format!("{:016x}", stable_hash(format!("{v:?}").as_bytes())))
    }
    pub fn precise_status(&self) -> Vec<Status> {
        let without = self.aperture.without_view(ViewId::Scip);
        let (done, jobs) = (self.done(), self.precise.jobs.lock().unwrap());
        self.applicable().iter().filter_map(|i| {
            let now = self.state_of(&**i)?;
            let mut s = jobs.get(i.id()).map(|j| j.status.clone()).unwrap_or_default();
            s.indexer = i.id().into();
            if s.state.is_empty() || matches!(s.state, "fresh" | "stale" | "waiting") { s.state = match done.get(i.id()) { None => "waiting", Some(d) if *d == now => "fresh", _ => "stale" }; }
            if matches!(s.state, "fresh" | "stale") { s.skipped = Skipped::of(&without.iter().map(|p| p.as_str()).filter(|p| i.covers(p)).collect::<Vec<_>>()); }
            Some(s)
        }).collect()
    }

    /// Run what is out of date, one at a time, until the service ends.
    pub(crate) fn keep_precise(self: &Arc<Self>) {
        let c = self.aperture.config().precise.clone();
        if !c.auto || self.applicable().is_empty() { return; }
        let limits = &self.aperture.config().limits;
        let (rest, after_failure) = (limits.of(&fronts::REST) as u32, Duration::from_secs(limits.of(&fronts::RETRY)));
        let weak = Arc::downgrade(self);
        std::thread::spawn(move || {
            let (mut seen, mut quiet) = (0, Instant::now());
            loop {
                std::thread::sleep(Duration::from_millis(200));
                let Some(s) = weak.upgrade() else { return };
                if s.precise.stop.over() { return; }
                let now = s.aperture.generation();
                if now != seen { (seen, quiet) = (now, Instant::now()); }
                if now == 0 || quiet.elapsed() < Duration::from_secs(c.quiet_seconds) { continue; }
                for i in s.applicable() {
                    let rested = s.precise.jobs.lock().unwrap().get(i.id()).is_none_or(|j| j.ended.is_none_or(|e| e.elapsed() >= if j.failed { after_failure } else { j.took * rest }));
                    if !rested { continue; }
                    let Some(state) = s.state_of(&*i) else { continue };
                    // What failed once fails again until something changes.
                    if s.done().get(i.id()) == Some(&state) || s.precise.jobs.lock().unwrap().get(i.id()).is_some_and(|j| j.tried.as_ref() == Some(&state)) { continue; }
                    let _ = s.run_indexer(&*i);
                }
            }
        });
    }
    /// Run every indexer that fits, now.
    pub fn index_precisely(&self) -> Result<Vec<Status>> {
        if self.aperture.modules().indexers.is_empty() { return Err(Error::invalid("indexers may run the project's build code; allow it with `aperture trust`, or once with --trust")); }
        for i in self.applicable() { if self.state_of(&*i).is_some() { self.run_indexer(&*i)?; } }
        Ok(self.precise_status())
    }
    fn run_indexer(&self, i: &dyn Indexer) -> Result<()> {
        let _turn = self.precise.turn.lock().unwrap();
        let set = |f: &mut dyn FnMut(&mut Job)| f(self.precise.jobs.lock().unwrap().entry(i.id().into()).or_default());
        self.refresh(&Default::default())?;
        let Some(state) = self.state_of(i) else { return Ok(()) };
        let versions = self.aperture.versions();
        let root = self.aperture.root();
        let work = self.aperture.index_dir()?.join("precise");
        std::fs::create_dir_all(&work)?;
        let output = work.join(format!("{:016x}.scip", stable_hash(i.id().as_bytes())));
        let _ = std::fs::remove_file(&output);
        let t = Instant::now();
        let got = (|| {
            let Some(mut argv) = i.command(root, &work, &output)? else { return Ok(None) };
            set(&mut |j| j.status = Status { state: "running", ..Default::default() });
            // People at the same computer come first.
            argv.splice(0..0, ["/usr/bin/nice", "-n", "10"].map(String::from));
            sidecar::run(root, &sidecar::Command { name: i.id().into(), argv, timeout: i.timeout(), raise: "timeout_seconds", output: 0 }, &self.precise.stop)?;
            let bytes = std::fs::read(&output).map_err(|e| Error::backend("indexer", format!("{} wrote no index: {e}", i.id())))?;
            let _w = crate::dispatch::turn(&self.precise.stop, || self.alone())?;
            self.aperture.import_view(ViewId::Scip, &bytes, Some(&versions), "").map(Some)
        })();
        let _ = std::fs::remove_file(&output);
        let took = t.elapsed();
        if matches!(got, Ok(Some(_))) {
            let mut d = self.done();
            d.insert(i.id().into(), state.clone());
            std::fs::write(self.done_file()?, serde_json::to_vec(&d).unwrap_or_default())?;
        }
        set(&mut |j| {
            j.status = match &got {
                Ok(Some((n, bad, _))) => Status { state: "fresh", took_ms: Some(took.as_millis() as u64), documents: Some(*n), rejected: Some(bad.len()), ..Default::default() },
                Ok(None) => Status { state: "not_installed", ..Default::default() },
                Err(e) => Status { state: "failed", took_ms: Some(took.as_millis() as u64), message: Some(e.to_string()), ..Default::default() },
            };
            (j.ended, j.took, j.tried, j.failed) = (Some(Instant::now()), took, Some(state.clone()), !matches!(got, Ok(Some(_))));
        });
        Ok(())
    }
}
