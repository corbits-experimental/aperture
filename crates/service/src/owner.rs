//! Several agents may use one project at once, but the embedded databases
//! allow a single writer. Whoever holds the lock owns the index and answers
//! the others over a local socket. If the owner exits, another takes over.

use crate::{Answer, Reply, Request, current::Current};
use aperture_lib::annotations::new_annotation_id;
use aperture_lib::model::{progress::Step, *};
use aperture_lib::fronts;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};


/// A short path outside the project: socket paths are limited to about 100
/// bytes. The directory must belong to this user and be closed to others. It
/// follows from the project alone and not from its settings, so that all who
/// use one project meet here, wherever its index is.
fn place(root: &Path, what: &str) -> Result<PathBuf> {
    let uid = unsafe { libc::getuid() };
    let dir = PathBuf::from(format!("/tmp/aperture-{uid}"));
    let _ = std::fs::DirBuilder::new().mode(0o700).create(&dir);
    let m = std::fs::symlink_metadata(&dir)?;
    if !m.is_dir() || m.uid() != uid || m.mode() & 0o077 != 0 { return Err(Error::invalid(format!("{} is not a private directory of this user", dir.display()))); }
    Ok(dir.join(format!("{:016x}.{what}", stable_hash(root.as_os_str().as_encoded_bytes()))))
}
fn socket(root: &Path) -> Result<PathBuf> { place(root, "sock") }
/// Takes a lock, unless someone else has it.
pub(crate) fn lock(file: &Path) -> Result<Option<File>> {
    let f = OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(file)?;
    match f.try_lock() {
        // Who holds it now, so that those who wait can see the queue move.
        Ok(()) => { let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()); f.set_len(0)?; (&f).write_all(format!("{} {now}", std::process::id()).as_bytes())?; Ok(Some(f)) }
        Err(std::fs::TryLockError::WouldBlock) => Ok(None), Err(std::fs::TryLockError::Error(e)) => Err(e.into()) }
}

enum Mode { Owner { service: Arc<Current>, _lock: Option<File>, _server: Option<Server> }, /// Connections that are not in use, and which owner they lead to.
    Remote(Vec<BufReader<UnixStream>>, u64) }
pub struct Client { root: PathBuf, share: bool, trust: bool, auto: bool, limits: Limits, mode: Mutex<Option<Mode>>, /// How many owners there have been.
    owners: AtomicU64 }
enum Way { Here(Arc<Current>), There(BufReader<UnixStream>, u64) }

impl Client {
    /// `share` answers other processes while this one lives; long-running
    /// front ends should, one-shot commands need not.
    pub fn new(root: &Path, share: bool, trust: bool) -> Result<Self> {
        let root = root.canonicalize().map_err(|e| Error::invalid(format!("{}: {e}", root.display())))?;
        // Whoever opens the project says what is wrong with its configuration.
        let limits = aperture_lib::read_config(&root).map(|c| c.limits).unwrap_or_default();
        Ok(Client { limits, root, share, trust, auto: false, mode: Mutex::new(None), owners: Default::default() })
    }
    /// Index a new project at the first question, however long it takes.
    pub fn auto_index(mut self, yes: bool) -> Self { self.auto = yes; self }
    pub fn ephemeral(root: &Path, trust: bool) -> Result<Self> {
        let c = Client::new(root, false, trust)?;
        *c.mode.lock().unwrap() = Some(Mode::Owner { service: Arc::new(Current::new(c.root.clone(), trust, true, false, true)?.expect("it has no index to share")), _lock: None, _server: None });
        Ok(c)
    }
    pub fn root(&self) -> &Path { &self.root }
    pub fn limits(&self) -> &Limits { &self.limits }

    fn connect(&self) -> Result<Mode> {
        let wait = Duration::from_secs(self.limits.of(&fronts::WAIT));
        let (mut end, mut holder) = (Instant::now() + wait, String::new());
        loop {
            if let Some(l) = lock(&place(&self.root, "lock")?)? && let Some(c) = Current::new(self.root.clone(), self.trust, false, self.share, self.auto)? {
                let service = Arc::new(c);
                let server = if self.share { Some(Server::start(&self.root, service.clone())?) } else { None };
                return Ok(Mode::Owner { service, _lock: Some(l), _server: server });
            }
            if let Ok(s) = UnixStream::connect(socket(&self.root)?) { return Ok(Mode::Remote(vec![BufReader::new(s)], self.owners.fetch_add(1, Relaxed))); }
            // A one-shot command holds the lock, or an owner is starting.
            let now = std::fs::read_to_string(place(&self.root, "lock")?).unwrap_or_default();
            if now != holder { (end, holder) = (Instant::now() + wait, now); }
            if Instant::now() > end { return Err(Error::invalid(format!("another process is using this index and did not finish within {} seconds; with `aperture serve` running, many can share it", wait.as_secs()))); }
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    /// Requests of several threads run side by side.
    fn way(&self) -> Result<Way> {
        let mut g = self.mode.lock().unwrap();
        if g.is_none() { *g = Some(self.connect()?); }
        match g.as_mut().unwrap() {
            Mode::Owner { service, .. } => Ok(Way::Here(service.clone())),
            Mode::Remote(idle, owner) => match idle.pop().map_or_else(|| UnixStream::connect(socket(&self.root)?).map(BufReader::new).map_err(Error::from), Ok) {
                Ok(s) => Ok(Way::There(s, *owner)),
                Err(_) => { *g = None; drop(g); self.way() }
            },
        }
    }
    pub fn call(&self, r: &Request) -> Result<Reply> { self.call_with(r, &Progress::default()) }
    /// `watch` says how far it is, wherever the work is done, and ends it.
    pub fn call_with(&self, r: &Request, watch: &Progress) -> Result<Reply> {
        // With its id fixed up front, a note can be sent again after a lost
        // connection without being stored twice.
        let named;
        let r = if r.op == "annotate" && !r.args.contains_key("id") {
            let mut q = r.clone();
            q.args.insert("id".into(), new_annotation_id().into());
            named = q;
            &named
        } else { r };
        let r = &Request { watch: true, ..r.clone() };
        for left in (0..self.limits.of(&fronts::TRIES)).rev() {
            let (mut s, owner) = match self.way()? { Way::Here(service) => return service.call(r, watch), Way::There(s, owner) => (s, owner) };
            let a = exchange(&mut s, r, watch);
            if a.is_ok() && let Some(Mode::Remote(idle, o)) = &mut *self.mode.lock().unwrap() && *o == owner { idle.push(s); }
            // To hang up is what tells the owner.
            watch.check()?;
            match a {
                Ok(Answer::Ok(r)) => return Ok(r),
                Ok(Answer::Progress(_)) => unreachable!("read by `exchange`"),
                Ok(Answer::Error { kind, message }) => return Err(match kind.as_str() { "not_found" => Error::NotFound(message), "invalid" => Error::Invalid(message), "unsupported" => Error::Unsupported(message), _ => Error::backend("owner", message) }),
                // The owner went away, so ask the next one. Repeating is safe:
                // only a removal that had already happened says "not found".
                Err(e) => { { let mut g = self.mode.lock().unwrap(); if matches!(&*g, Some(Mode::Remote(_, o)) if *o == owner) { *g = None; } } if left == 0 { return Err(Error::backend("owner", format!("connection lost: {e}"))); } }
            }
        }
        unreachable!()
    }
}
impl Drop for Client {
    fn drop(&mut self) { if let Ok(Some(Mode::Owner { service, .. })) = self.mode.get_mut() { service.end(); } }
}
fn exchange(s: &mut BufReader<UnixStream>, r: &Request, watch: &Progress) -> std::io::Result<Answer> {
    let mut b = serde_json::to_vec(r)?;
    b.push(b'\n');
    s.get_mut().write_all(&b)?;
    let mut now: Option<Step> = None;
    let mut l = Vec::new();
    s.get_ref().set_read_timeout(Some(LOOK))?;
    loop {
        // A line may come in pieces, with a pause between them.
        match s.read_until(b'\n', &mut l) {
            Ok(_) if l.last() != Some(&b'\n') => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            Ok(_) => match serde_json::from_slice(&l)? { Answer::Progress(n) => { drop(now.take()); now = Some(watch.step_at(n)); l.clear(); } a => return Ok(a) },
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => {}
            Err(e) => return Err(e),
        }
        if watch.over() { return Err(std::io::ErrorKind::Interrupted.into()); }
    }
}

/// How often either side looks at the other during long work.
const LOOK: Duration = Duration::from_millis(200);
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
                        let a = match serde_json::from_slice::<Request>(&l) { Ok(q) if q.watch => { let Some(a) = watched(&service, &q, &mut w) else { return }; a } Ok(q) => answer(&service, &q, &Progress::default()), Err(e) => Answer::Error { kind: "invalid".into(), message: e.to_string() } };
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
/// The answer, with word of how far it is until then; `None` if nobody waits
/// for it any more.
fn watched(s: &Current, q: &Request, to: &mut UnixStream) -> Option<Answer> {
    let watch = Progress::default();
    std::thread::scope(|t| {
        let (tell, told) = std::sync::mpsc::channel();
        let w = watch.clone();
        t.spawn(move || { let _ = tell.send(answer(s, q, &w)); });
        let mut last = None;
        loop {
            match told.recv_timeout(LOOK) { Ok(a) => return Some(a), Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Some(Answer::Error { kind: "backend".into(), message: "the request failed".into() }), Err(_) => {} }
            if gone(to) { watch.stop(); }
            let now = watch.now();
            if now != last && let Some(n) = &now && !watch.over() {
                let mut b = serde_json::to_vec(&Answer::Progress(n.clone())).ok()?;
                b.push(b'\n');
                if to.write_all(&b).is_err() { watch.stop(); }
            }
            last = now;
            if watch.over() { let _ = told.recv(); return None; }
        }
    })
}
/// Has the other side hung up?
fn gone(s: &UnixStream) -> bool {
    let mut b = [0u8; 1];
    // SAFETY: reads at most one byte into a buffer of one, and leaves it there.
    unsafe { libc::recv(s.as_raw_fd(), b.as_mut_ptr().cast(), 1, libc::MSG_PEEK | libc::MSG_DONTWAIT) == 0 }
}
fn answer(s: &Current, q: &Request, watch: &Progress) -> Answer {
    match s.call(q, watch) {
        Ok(r) => Answer::Ok(r),
        Err(e) => Answer::Error { kind: match &e { Error::NotFound(_) => "not_found", Error::Invalid(_) => "invalid", Error::Unsupported(_) => "unsupported", _ => "backend" }.into(), message: match e { Error::NotFound(m) | Error::Invalid(m) | Error::Unsupported(m) => m, e => e.to_string() } },
    }
}
/// Own the index and answer others until the process ends.
pub fn serve(root: &Path, trust: bool) -> Result<()> {
    let c = Client::new(root, true, trust)?;
    c.call(&Request::new("status", Default::default()))?;
    if matches!(*c.mode.lock().unwrap(), Some(Mode::Remote(..))) { return Err(Error::invalid("another process already serves this project")); }
    loop { std::thread::park(); }
}
