//! The service as `aperture.toml` describes it now. Whoever edits that file, or
//! grants trust, should not have to restart a server to see the effect.

use crate::{Reply, Request, Service, trust};
use aperture_lib::model::*;
use aperture_lib::{Aperture, Options};
use crate::owner::lock;
use std::fs::File;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime};

/// How long background work may take to let go of the index.
const LET_GO: Duration = Duration::from_secs(30);

/// What a service was opened with.
#[derive(PartialEq, Clone)]
struct Basis { config: Option<Vec<u8>>, trust: Option<SystemTime> }

pub(crate) struct Current {
    pub root: PathBuf,
    pub trust: bool,
    pub ephemeral: bool,
    /// Index a new project without being told to.
    pub auto: bool,
    /// Answer others, follow file events and work ahead between questions.
    pub stays: bool,
    /// Held for reading by every request, so that none loses its index.
    open: RwLock<(Option<Basis>, Option<Arc<Service>>)>,
    /// The index itself, too, has one owner: the common lock is in a place
    /// that some systems clean up.
    index: Mutex<Option<File>>,
}
impl Current {
    pub fn new(root: PathBuf, trust: bool, ephemeral: bool, stays: bool, auto: bool) -> Result<Option<Self>> {
        let c = Current { root, trust, ephemeral, stays, auto, open: Default::default(), index: Default::default() };
        Ok(if c.renew(c.basis())? { Some(c) } else { None })
    }
    fn basis(&self) -> Basis { Basis { config: aperture_lib::config_text(&self.root), trust: trust::changed() } }
    pub fn call(&self, r: &Request, watch: &Progress) -> Result<Reply> {
        loop {
            let now = self.basis();
            if let (Some(was), Some(s)) = &*self.open.read().unwrap() && *was == now { return s.call_with(r, watch); }
            if !self.renew(now)? { return Err(Error::invalid("another process uses the index that aperture.toml now names")); }
        }
    }
    /// The databases can be open only once: let go of them, then open again.
    /// False if someone else has them.
    fn renew(&self, now: Basis) -> Result<bool> {
        // While the file is wrong the old service waits for a better one.
        let config = aperture_lib::read_config(&self.root)?;
        // An indexer may run for minutes; what it would say is out of date.
        if let Some(s) = &self.open.read().unwrap().1 { s.precise.stop(); }
        let mut g = self.open.write().unwrap();
        if g.0.as_ref() == Some(&now) { return Ok(true); }
        if let Some(s) = g.1.take() { g.0 = None; close(s)?; }
        if !self.ephemeral {
            let mut held = self.index.lock().unwrap();
            *held = None;
            let dir = aperture_lib::index_dir(&self.root, &config)?;
            std::fs::create_dir_all(&dir)?;
            *held = lock(&dir.join("lock"))?;
            if held.is_none() { return Ok(false); }
        }
        let a = Aperture::open(&self.root, Options { ephemeral: self.ephemeral, trust_project: self.trust || trust::is_trusted(&self.root), config: None })?;
        // Without events every request walks the project, as one-shot commands do.
        if self.stays && let Err(e) = a.watch_files() { eprintln!("aperture: not watching files: {e}"); }
        if self.stays { a.stay(); }
        // A server was started to do this work. A command that someone waits
        // for says first that it will take long.
        a.ask_first(!(self.auto || self.stays || self.ephemeral || config.auto_index));
        let s = Arc::new(Service::new(a));
        if self.stays { s.keep_warm(); s.keep_precise(); }
        *g = (Some(now), Some(s));
        Ok(true)
    }
    /// The longest request that others may send.
    pub fn limits(&self) -> Limits { self.open.read().unwrap().1.as_ref().map(|s| s.aperture.config().limits.clone()).unwrap_or_default() }
    /// Before the process ends: threads that serve others outlive their client.
    pub fn end(&self) { if let Some(s) = &self.open.read().unwrap().1 { s.precise.stop(); let _ = s.aperture.settle(); } }
}
fn close(s: Arc<Service>) -> Result<()> {
    s.precise.stop();
    let (mut s, end) = (s, std::time::Instant::now() + LET_GO);
    loop {
        match Arc::try_unwrap(s) { Ok(_) => return Ok(()), Err(x) => s = x }
        if std::time::Instant::now() > end { return Err(Error::invalid("aperture.toml changed, but work in the background still uses the index; try again in a moment")); }
        std::thread::sleep(Duration::from_millis(5));
    }
}
