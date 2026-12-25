//! Several agents may use one project at once, but the embedded databases
//! allow a single writer. Whoever holds the lock owns the index and answers
//! the others over a local socket. If the owner exits, another takes over.

use crate::{Answer, Reply, Request, current::Current};
use aperture_lib::engine::new_annotation_id;
use aperture_lib::model::*;
use aperture_lib::{fronts, index_dir};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};


/// A short path outside the project: socket paths are limited to about 100
/// bytes. The directory must belong to this user and be closed to others.
fn socket(root: &Path) -> Result<PathBuf> {
    let uid = unsafe { libc::getuid() };
    let dir = PathBuf::from(format!("/tmp/aperture-{uid}"));
    let _ = std::fs::DirBuilder::new().mode(0o700).create(&dir);
    let m = std::fs::symlink_metadata(&dir)?;
    if !m.is_dir() || m.uid() != uid || m.mode() & 0o077 != 0 { return Err(Error::invalid(format!("{} is not a private directory of this user", dir.display()))); }
    Ok(dir.join(format!("{:016x}.sock", stable_hash(root.as_os_str().as_encoded_bytes()))))
}
fn lock(root: &Path) -> Result<Option<File>> {
    let d = index_dir(root);
    std::fs::create_dir_all(&d)?;
    let f = OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(d.join("lock"))?;
    match f.try_lock() {
        // Who holds it now, so that those who wait can see the queue move.
        Ok(()) => { let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()); f.set_len(0)?; (&f).write_all(format!("{} {now}", std::process::id()).as_bytes())?; Ok(Some(f)) }
        Err(std::fs::TryLockError::WouldBlock) => Ok(None), Err(std::fs::TryLockError::Error(e)) => Err(e.into()) }
}

enum Mode { Owner { service: Arc<Current>, _lock: Option<File>, _server: Option<Server> }, Remote(BufReader<UnixStream>) }
pub struct Client { root: PathBuf, share: bool, trust: bool, limits: Limits, mode: Mutex<Option<Mode>> }

impl Client {
    /// `share` answers other processes while this one lives; long-running
    /// front ends should, one-shot commands need not.
    pub fn new(root: &Path, share: bool, trust: bool) -> Result<Self> {
        let root = root.canonicalize().map_err(|e| Error::invalid(format!("{}: {e}", root.display())))?;
        // Whoever opens the project says what is wrong with its configuration.
        let limits = aperture_lib::read_config(&root).map(|c| c.limits).unwrap_or_default();
        Ok(Client { limits, root, share, trust, mode: Mutex::new(None) })
    }
    pub fn ephemeral(root: &Path, trust: bool) -> Result<Self> {
        let c = Client::new(root, false, trust)?;
        *c.mode.lock().unwrap() = Some(Mode::Owner { service: Arc::new(Current::new(c.root.clone(), trust, true, false)?), _lock: None, _server: None });
        Ok(c)
    }
    pub fn root(&self) -> &Path { &self.root }
    pub fn limits(&self) -> &Limits { &self.limits }

    fn connect(&self) -> Result<Mode> {
        let wait = Duration::from_secs(self.limits.of(&fronts::WAIT));
        let (mut end, mut holder) = (Instant::now() + wait, String::new());
        loop {
            if let Some(l) = lock(&self.root)? {
                let service = Arc::new(Current::new(self.root.clone(), self.trust, false, self.share)?);
                let server = if self.share { Some(Server::start(&self.root, service.clone())?) } else { None };
                return Ok(Mode::Owner { service, _lock: Some(l), _server: server });
            }
            if let Ok(s) = UnixStream::connect(socket(&self.root)?) { return Ok(Mode::Remote(BufReader::new(s))); }
            // A one-shot command holds the lock, or an owner is starting.
            let now = std::fs::read_to_string(index_dir(&self.root).join("lock")).unwrap_or_default();
            if now != holder { (end, holder) = (Instant::now() + wait, now); }
            if Instant::now() > end { return Err(Error::invalid(format!("another process is using this index and did not finish within {} seconds; with `aperture serve` running, many can share it", wait.as_secs()))); }
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    pub fn call(&self, r: &Request) -> Result<Reply> {
        // With its id fixed up front, a note can be sent again after a lost
        // connection without being stored twice.
        let named;
        let r = if r.op == "annotate" && !r.args.contains_key("id") {
            let mut q = r.clone();
            q.args.insert("id".into(), new_annotation_id().into());
            named = q;
            &named
        } else { r };
        let mut g = self.mode.lock().unwrap();
        for left in (0..self.limits.of(&fronts::TRIES)).rev() {
            if g.is_none() { *g = Some(self.connect()?); }
            let a = match g.as_mut().unwrap() {
                Mode::Owner { service, .. } => return service.call(r),
                Mode::Remote(s) => exchange(s, r),
            };
            match a {
                Ok(Answer::Ok(r)) => return Ok(r),
                Ok(Answer::Error { kind, message }) => return Err(match kind.as_str() { "not_found" => Error::NotFound(message), "invalid" => Error::Invalid(message), "unsupported" => Error::Unsupported(message), _ => Error::backend("owner", message) }),
                // The owner went away, so ask the next one. Repeating is safe:
                // only a removal that had already happened says "not found".
                Err(e) => { *g = None; if left == 0 { return Err(Error::backend("owner", format!("connection lost: {e}"))); } }
            }
        }
        unreachable!()
    }
}
impl Drop for Client {
    fn drop(&mut self) { if let Ok(Some(Mode::Owner { service, .. })) = self.mode.get_mut() { service.end(); } }
}
fn exchange(s: &mut BufReader<UnixStream>, r: &Request) -> std::io::Result<Answer> {
    let mut b = serde_json::to_vec(r)?;
    b.push(b'\n');
    s.get_mut().write_all(&b)?;
    let mut l = String::new();
    if s.read_line(&mut l)? == 0 { return Err(std::io::ErrorKind::UnexpectedEof.into()); }
    Ok(serde_json::from_str(&l)?)
}

struct Server { path: PathBuf, inode: u64 }
impl Server {
    fn start(root: &Path, service: Arc<Current>) -> Result<Self> {
        let path = socket(root)?;
        // Holding the lock proves that any existing socket is a leftover.
        let _ = std::fs::remove_file(&path);
        let l = UnixListener::bind(&path)?;
        let inode = std::fs::metadata(&path)?.ino();
        let longest = service.limits().of(&fronts::REQUEST) << 20;
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let service = service.clone();
                std::thread::spawn(move || {
                    let Ok(mut w) = s.try_clone() else { return };
                    let mut r = BufReader::new(s);
                    loop {
                        let mut l = Vec::new();
                        match r.by_ref().take(longest).read_until(b'\n', &mut l) { Ok(0) | Err(_) => return, _ => {} }
                        if l.last() != Some(&b'\n') { return; }
                        let a = match serde_json::from_slice::<Request>(&l) { Ok(q) => answer(&service, &q), Err(e) => Answer::Error { kind: "invalid".into(), message: e.to_string() } };
                        let Ok(mut b) = serde_json::to_vec(&a) else { return };
                        b.push(b'\n');
                        if w.write_all(&b).is_err() { return; }
                    }
                });
            }
        });
        Ok(Server { path, inode })
    }
}
impl Drop for Server {
    fn drop(&mut self) { if std::fs::metadata(&self.path).is_ok_and(|m| m.ino() == self.inode) { let _ = std::fs::remove_file(&self.path); } }
}
fn answer(s: &Current, q: &Request) -> Answer {
    match s.call(q) {
        Ok(r) => Answer::Ok(r),
        Err(e) => Answer::Error { kind: match &e { Error::NotFound(_) => "not_found", Error::Invalid(_) => "invalid", Error::Unsupported(_) => "unsupported", _ => "backend" }.into(), message: match e { Error::NotFound(m) | Error::Invalid(m) | Error::Unsupported(m) => m, e => e.to_string() } },
    }
}
/// Own the index and answer others until the process ends.
pub fn serve(root: &Path, trust: bool) -> Result<()> {
    let c = Client::new(root, true, trust)?;
    c.call(&Request { op: "status".into(), args: Default::default() })?;
    if matches!(*c.mode.lock().unwrap(), Some(Mode::Remote(_))) { return Err(Error::invalid("another process already serves this project")); }
    loop { std::thread::park(); }
}
