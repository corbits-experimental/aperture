//! Files as they are now: their text, and the syntax tree of that text. Each
//! question asks for those of most files, some several times, so they stay in
//! memory for as long as the file on disk is the same one. Nobody who asks
//! can tell, except by the clock.

use aperture_model::BlobId;
use aperture_module_api::tree_sitter::Tree;
use rustc_hash::FxHashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::{Duration, SystemTime};

/// Part of the memory for the text and syntax trees of files, kept from
/// question to question; other files are read again each time.
pub(crate) const KEPT: u64 = 30;
/// A tree takes about 36 times its text.
const TREE: usize = 37;
/// A file that changed just before it was read may change again and look the
/// same, as clocks of file systems are coarse.
const SETTLED: Duration = Duration::from_secs(2);

/// What changes whenever a file does.
#[derive(Clone, Copy, PartialEq)]
struct Stamp { file: (u64, u64), size: u64, written: (i64, i64), changed: (i64, i64) }
impl Stamp {
    #[cfg(unix)]
    fn of(path: &Path) -> Option<Stamp> {
        use std::os::unix::fs::MetadataExt;
        let m = std::fs::metadata(path).ok()?;
        Some(Stamp { file: (m.dev(), m.ino()), size: m.size(), written: (m.mtime(), m.mtime_nsec()), changed: (m.ctime(), m.ctime_nsec()) })
    }
    /// Elsewhere a file is read each time.
    #[cfg(not(unix))]
    fn of(_: &Path) -> Option<Stamp> { None }
    fn is_settled(&self) -> bool {
        let Some(limit) = SystemTime::now().checked_sub(SETTLED).and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()) else { return false };
        self.written.0.max(self.changed.0) < limit.as_secs() as i64
    }
}
pub(crate) struct Text { pub src: String, /// In bytes, on disk.
    pub size: u64, blob: OnceLock<BlobId>, tree: OnceLock<Option<Tree>> }
impl Text {
    fn new(bytes: Vec<u8>) -> Text {
        let (size, blob) = (bytes.len() as u64, OnceLock::new());
        let src = String::from_utf8(bytes).unwrap_or_else(|e| { let _ = blob.set(BlobId::of(e.as_bytes())); String::from_utf8_lossy(e.as_bytes()).into_owned() });
        Text { src, size, blob, tree: OnceLock::new() }
    }
    pub fn blob(&self) -> BlobId { *self.blob.get_or_init(|| BlobId::of(self.src.as_bytes())) }
}
pub(crate) struct Texts { all: RwLock<FxHashMap<String, (Stamp, Arc<Text>)>>, size: AtomicUsize, most: usize }
impl Texts {
    /// `most` is in bytes.
    pub fn new(most: usize) -> Texts { Texts { all: Default::default(), size: Default::default(), most } }
    /// The text of a file; `read` gets it from the disk.
    pub fn get<E>(&self, path: &str, at: &Path, read: impl FnOnce() -> Result<Vec<u8>, E>) -> Result<Arc<Text>, E> {
        // Before it is read, so that a change in between shows the next time.
        let stamp = Stamp::of(at);
        if let Some(s) = stamp && let Some((old, t)) = self.all.read().unwrap().get(path) && *old == s { return Ok(t.clone()); }
        let text = read().map(|b| Arc::new(Text::new(b)));
        let mut all = self.all.write().unwrap();
        if let Some((_, old)) = all.remove(path) { self.size.fetch_sub(old.src.len(), Ordering::Relaxed); }
        let text = text?;
        if let Some(s) = stamp.filter(Stamp::is_settled) && (self.size.load(Ordering::Relaxed) + text.src.len()) * TREE <= self.most {
            self.size.fetch_add(text.src.len(), Ordering::Relaxed);
            all.insert(path.into(), (s, text.clone()));
        }
        Ok(text)
    }
    /// The tree of a piece of code, which mostly is the whole text of a file.
    pub fn tree(&self, path: &str, src: &str, parse: impl FnOnce() -> Option<Tree>) -> Option<Tree> {
        let whole = self.all.read().unwrap().get(path).filter(|t| t.1.src == src).map(|t| t.1.clone());
        match whole { Some(t) => t.tree.get_or_init(parse).clone(), None => parse() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn file(name: &str) -> std::path::PathBuf { let d = std::env::temp_dir().join(format!("aperture-text-{}", std::process::id())); std::fs::create_dir_all(&d).unwrap(); d.join(name) }
    fn age(p: &Path, seconds: u64) { std::fs::File::options().write(true).open(p).unwrap().set_modified(SystemTime::now() - Duration::from_secs(seconds)).unwrap(); }

    #[test]
    fn a_change_is_seen_even_if_it_looks_alike() {
        let (p, texts) = (file("a"), Texts::new(1 << 20));
        let now = || texts.get("a", &p, || std::fs::read(&p)).unwrap().src.clone();
        for text in ["one", "two", "six"] {
            // Same size, and the time of its last change set back.
            std::fs::write(&p, text).unwrap();
            age(&p, 3600);
            assert_eq!(now(), text);
        }
        std::fs::remove_file(&p).unwrap();
        assert!(texts.get("a", &p, || std::fs::read(&p)).is_err());
        assert_eq!(texts.size.load(Ordering::Relaxed), 0);
    }
    #[test]
    fn a_settled_file_is_read_once() {
        let (p, texts) = (file("b"), Texts::new(1 << 20));
        std::fs::write(&p, b"a\xffb").unwrap();
        std::thread::sleep(SETTLED + Duration::from_millis(1100));
        let t = texts.get("b", &p, || std::fs::read(&p)).unwrap();
        assert_eq!((t.src.as_str(), t.size, t.blob()), ("a\u{fffd}b", 3, BlobId::of(b"a\xffb")));
        let again = texts.get("b", &p, || -> std::io::Result<Vec<u8>> { panic!("read twice") }).unwrap();
        assert!(Arc::ptr_eq(&t, &again));
        std::fs::write(&p, "abc").unwrap();
        assert_eq!(texts.get("b", &p, || std::fs::read(&p)).unwrap().src, "abc");
        std::fs::remove_file(&p).unwrap();
    }
}
