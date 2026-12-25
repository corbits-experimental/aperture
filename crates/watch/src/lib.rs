//! Which files changed, from the operating system instead of a directory walk.
//!
//! Events arrive late, so "no events" does not mean "no changes". Before
//! answering, a marker file is written and its own event awaited, twice: by
//! then every earlier change has been reported too. When that takes too long, or events
//! were dropped, the answer is "unsure" and the caller must look for itself.

use aperture_model::*;
use aperture_module_api::Watcher;
use notify::{Event, EventKind, RecursiveMode, Watcher as _};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Beyond this many paths a full walk is as fast.
const MOST: Limit = Limit::new("watched_paths", 2_000, "Changed files that are remembered between two questions; after more the whole project is walked.").within(1, 100_000_000);
const PATIENCE: Limit = Limit::new("watch_wait_ms", 60, "How long to wait for word of the last changes; without it the whole project is walked.").within(1, 60_000);
pub const LIMITS: &[&Limit] = &[&MOST, &PATIENCE];

#[derive(Default)]
struct Heard { paths: BTreeSet<String>, unsure: bool, marker: u64 }
pub struct FileWatcher { patience: Duration, dir: PathBuf, heard: Arc<(Mutex<Heard>, Condvar)>, next: Mutex<u64>, _os: notify::RecommendedWatcher }

const MARK: &str = "sync-";

impl FileWatcher {
    /// Watch `root`; markers are written to `dir`, which must be inside it.
    pub fn start(root: &Path, dir: &Path, limits: &Limits) -> Result<Self> {
        let (most, patience) = (limits.size(&MOST), Duration::from_millis(limits.of(&PATIENCE)));
        let err = |e: notify::Error| Error::backend("watch", e);
        let (root, dir) = (root.canonicalize()?, dir.canonicalize()?);
        // Left behind by a process that was killed.
        for f in std::fs::read_dir(&dir)?.flatten() { if f.file_name().to_string_lossy().starts_with(MARK) { let _ = std::fs::remove_file(f.path()); } }
        let heard = Arc::new((Mutex::new(Heard::default()), Condvar::new()));
        let (h, r, d) = (heard.clone(), root.clone(), dir.clone());
        let mut os = notify::recommended_watcher(move |e: notify::Result<Event>| {
            let mut g = h.0.lock().unwrap();
            let Ok(e) = e else { g.unsure = true; h.1.notify_all(); return };
            if e.need_rescan() { g.unsure = true; }
            if matches!(e.kind, EventKind::Access(_)) { return; }
            for p in &e.paths {
                if let Ok(m) = p.strip_prefix(&d) {
                    if let Some(n) = m.to_str().and_then(|m| m.strip_prefix(MARK)).and_then(|n| n.parse().ok()) { g.marker = g.marker.max(n); h.1.notify_all(); }
                    continue;
                }
                match p.strip_prefix(&r).map(|p| p.to_str()) {
                    // The root itself was replaced, or a name is not text.
                    Ok(Some("") | None) | Err(_) => g.unsure = true,
                    Ok(Some(p)) => if p == ".git/info/exclude" { g.unsure = true; } else if !p.split('/').any(|c| matches!(c, ".git" | ".aperture" | "node_modules")) {
                        if g.paths.len() < most { g.paths.insert(p.into()); } else { g.unsure = true; }
                    }
                }
            }
        }).map_err(err)?;
        os.watch(&root, RecursiveMode::Recursive).map_err(err)?;
        Ok(FileWatcher { patience, dir, heard, next: Mutex::new(0), _os: os })
    }
}
impl Watcher for FileWatcher {
    // The marker returns in 1 to 12 ms; small projects walk faster.
    fn beats(&self, walk: Duration) -> bool { walk >= Duration::from_millis(8) }
    fn changes(&self) -> Option<Vec<String>> {
        let mut next = self.next.lock().unwrap();
        let end = Instant::now() + self.patience;
        // Events of one moment may arrive out of order. Measured: one marker
        // overtook a change once in 4,000 tries, two never in 270,000.
        let sure = self.trip(&mut next, end) && self.trip(&mut next, end);
        let mut g = self.heard.0.lock().unwrap();
        let sure = sure && !g.unsure;
        g.unsure = false;
        let paths = std::mem::take(&mut g.paths);
        drop(g);
        sure.then(|| paths.into_iter().collect())
    }
}
impl FileWatcher {
    /// Write a marker and wait for its event.
    fn trip(&self, next: &mut u64, end: Instant) -> bool {
        *next += 1;
        let f = self.dir.join(format!("{MARK}{next}"));
        if std::fs::write(&f, b"").is_err() { return false; }
        let mut g = self.heard.0.lock().unwrap();
        while g.marker < *next && !g.unsure {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() { break; }
            g = self.heard.1.wait_timeout(g, left).unwrap().0;
        }
        let back = g.marker >= *next;
        drop(g);
        let _ = std::fs::remove_file(&f);
        back
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_change_is_reported_before_the_answer() {
        let d = tempfile::tempdir().unwrap();
        let m = d.path().join(".aperture");
        std::fs::create_dir_all(&m).unwrap();
        std::fs::create_dir(d.path().join("sub")).unwrap();
        let w = FileWatcher::start(d.path(), &m, &Limits::default()).unwrap();
        w.changes();
        let (mut sure, mut took) = (0, vec![]);
        for i in 0..300 {
            let p = format!("sub/f{}", i % 7);
            std::fs::write(d.path().join(&p), i.to_string()).unwrap();
            let t = Instant::now();
            if let Some(c) = w.changes() { sure += 1; took.push(t.elapsed()); assert!(c.contains(&p), "round {i}: {p} not in {c:?}"); }
        }
        took.sort();
        eprintln!("sure {sure} of 300, half within {:?}, slowest {:?}", took[took.len() / 2], took.last());
        assert!(sure > 150, "only {sure} of 300 answers were sure");
    }
}
