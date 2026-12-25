//! The service as `aperture.toml` describes it now. Whoever edits that file, or
//! grants trust, should not have to restart a server to see the effect.

use crate::{Reply, Request, Service, trust};
use aperture_lib::model::*;
use aperture_lib::{Aperture, Options};
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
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
    /// Answer others, follow file events and work ahead between questions.
    pub stays: bool,
    /// Held for reading by every request, so that none loses its index.
    open: RwLock<(Option<Basis>, Option<Arc<Service>>)>,
}
impl Current {
    pub fn new(root: PathBuf, trust: bool, ephemeral: bool, stays: bool) -> Result<Self> {
        let c = Current { root, trust, ephemeral, stays, open: Default::default() };
        c.renew(c.basis())?;
        Ok(c)
    }
    fn basis(&self) -> Basis { Basis { config: aperture_lib::config_text(&self.root), trust: trust::changed() } }
    pub fn call(&self, r: &Request, watch: &Progress) -> Result<Reply> {
        loop {
            let now = self.basis();
            if let (Some(was), Some(s)) = &*self.open.read().unwrap() && *was == now { return s.call_with(r, watch); }
            self.renew(now)?;
        }
    }
    /// The databases can be open only once: let go of them, then open again.
    fn renew(&self, now: Basis) -> Result<()> {
        // While the file is wrong the old service waits for a better one.
        aperture_lib::read_config(&self.root)?;
        // An indexer may run for minutes; what it would say is out of date.
        if let Some(s) = &self.open.read().unwrap().1 { s.precise.stop(); }
        let mut g = self.open.write().unwrap();
        if g.0.as_ref() == Some(&now) { return Ok(()); }
        if let Some(s) = g.1.take() { g.0 = None; close(s)?; }
        let a = Aperture::open(&self.root, Options { ephemeral: self.ephemeral, trust_project: self.trust || trust::is_trusted(&self.root), config: None })?;
        // Without events every request walks the project, as one-shot commands do.
        if self.stays && let Err(e) = a.watch_files() { eprintln!("aperture: not watching files: {e}"); }
        if self.stays { a.stay(); }
        let s = Arc::new(Service::new(a));
        if self.stays { s.keep_warm(); s.keep_precise(); }
        *g = (Some(now), Some(s));
        Ok(())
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
