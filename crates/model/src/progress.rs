//! Work that someone waits for: what it does, how far it is, and whether to go
//! on. Whoever does long work says so here; whoever waits looks here.

use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Shared by the one who works and the one who waits: a clone is the same work.
#[derive(Clone, Default)]
pub struct Progress { work: Arc<Work>, until: Option<Until> }
/// A time to end by, and what to say then.
#[derive(Clone)]
struct Until { end: Instant, says: Arc<str> }
#[derive(Default)]
struct Work { stop: AtomicBool, steps: Mutex<Vec<Arc<Count>>> }
struct Count { what: String, done: AtomicUsize, of: usize, /// Looks at the clock now and then.
    looks: AtomicU64 }
/// What is being done now.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Now { pub what: String, pub done: usize, /// 0 if nobody knows.
    pub of: usize }

impl Progress {
    /// Asks the work to end. It ends with an error, and keeps nothing half done.
    pub fn stop(&self) { self.work.stop.store(true, Relaxed); }
    /// The same work, which gives up after some time; `0` is no limit.
    pub fn within(&self, seconds: u64, says: &str) -> Progress {
        if seconds == 0 { return self.clone(); }
        let end = Instant::now() + Duration::from_secs(seconds);
        // Who waits for less already goes on doing so.
        match &self.until { Some(u) if u.end <= end => self.clone(), _ => Progress { work: self.work.clone(), until: Some(Until { end, says: says.into() }) } }
    }
    /// Is there no point in going on? For loops that cannot fail; whoever
    /// gathers what they made asks [`Progress::check`] before using it.
    pub fn over(&self) -> bool { self.work.stop.load(Relaxed) || self.until.as_ref().is_some_and(|u| Instant::now() >= u.end) }
    pub fn check(&self) -> Result<()> {
        if self.work.stop.load(Relaxed) { return Err(Error::invalid("stopped")); }
        let Some(u) = self.until.as_ref().filter(|u| Instant::now() >= u.end) else { return Ok(()) };
        let now = self.now().map(|n| format!(" at {n}")).unwrap_or_default();
        Err(Error::invalid(format!("{}{now}", u.says)))
    }
    /// Begins a step of `of` parts, or 0 if that is unknown. It lasts as long
    /// as what this returns.
    pub fn step(&self, what: impl Into<String>, of: usize) -> Step {
        let c = Arc::new(Count { what: what.into(), done: AtomicUsize::new(0), of, looks: AtomicU64::new(0) });
        self.work.steps.lock().unwrap().push(c.clone());
        Step { of: self.clone(), count: c }
    }
    /// A step that someone else counts, such as another process.
    pub fn step_at(&self, n: Now) -> Step { let s = self.step(n.what, n.of); s.count.done.store(n.done, Relaxed); s }
    /// The outermost step whose length is known says most about how long it
    /// will take.
    pub fn now(&self) -> Option<Now> {
        let s = self.work.steps.lock().unwrap();
        let c = s.iter().find(|c| c.of > 1).or(s.last())?;
        Some(Now { what: c.what.clone(), done: c.done.load(Relaxed).min(c.of.max(1)), of: c.of })
    }
}
impl std::fmt::Display for Now {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { if self.of > 1 { write!(f, "{}: {} of {}", self.what, self.done, self.of) } else { f.write_str(&self.what) } }
}
pub struct Step { of: Progress, count: Arc<Count> }
impl Step {
    /// One part more is done. Fails if there is no point in going on.
    pub fn tick(&self) -> Result<()> {
        self.count.done.fetch_add(1, Relaxed);
        if self.of.work.stop.load(Relaxed) || self.count.looks.fetch_add(1, Relaxed) & 15 == 0 { self.of.check()?; }
        Ok(())
    }
    /// The same for a loop that cannot fail: whether to go on.
    pub fn next(&self) -> bool { self.tick().is_ok() }
}
impl Drop for Step { fn drop(&mut self) { self.of.work.steps.lock().unwrap().retain(|c| !Arc::ptr_eq(c, &self.count)); } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn says_what_it_does() {
        let w = Progress::default();
        assert_eq!(w.now(), None);
        let _a = w.step("asks", 0);
        let b = w.step("functions", 3);
        { let _c = w.step("files", 9); b.tick().unwrap(); assert_eq!(w.now().unwrap().to_string(), "functions: 1 of 3"); }
        drop(b);
        assert_eq!(w.now().unwrap().to_string(), "asks");
    }
    #[test]
    fn ends_early() {
        let w = Progress::default();
        let s = w.step("a", 2);
        w.clone().stop();
        assert!(w.over() && !s.next() && w.check().is_err());
        let w = Progress::default();
        let short = w.within(1, "more than 1 s");
        // A part may not take longer than the whole.
        assert!(short.within(100, "x").until.unwrap().end == short.until.as_ref().unwrap().end);
        std::thread::sleep(Duration::from_millis(1010));
        assert!(short.over() && !w.over());
        let _s = w.step("files", 3);
        assert_eq!(short.check().unwrap_err().to_string(), "more than 1 s at files: 0 of 3");
    }
}
