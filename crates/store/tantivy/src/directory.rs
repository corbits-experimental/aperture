//! Tantivy's file directory with cheaper syncing.
//!
//! Rust's `sync_data` empties the drive's own cache on macOS, about 5 ms for
//! each of the 15 files of a commit. A plain `fsync` hands the data to the
//! drive. That is enough here: the engine marks an update complete in the fact
//! store afterwards, with a full flush that covers these files too, and
//! rebuilds the index when that mark is missing.

use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tantivy::directory::error::{DeleteError, LockError, OpenDirectoryError, OpenReadError, OpenWriteError};
use tantivy::directory::{AntiCallToken, Directory, DirectoryLock, FileHandle, Lock, MmapDirectory, TerminatingWrite, WatchCallback, WatchHandle, WritePtr};

fn sync(f: &File) -> io::Result<()> {
    if unsafe { libc::fsync(f.as_raw_fd()) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[derive(Clone, Debug)]
pub struct Quick { inner: MmapDirectory, root: PathBuf }
impl Quick {
    pub fn open(root: &Path) -> Result<Self, OpenDirectoryError> { Ok(Quick { inner: MmapDirectory::open(root)?, root: root.into() }) }
}
struct Out(File);
impl Write for Out {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> { self.0.write(b) }
    fn flush(&mut self) -> io::Result<()> { self.0.flush() }
}
impl TerminatingWrite for Out {
    fn terminate_ref(&mut self, _: AntiCallToken) -> io::Result<()> { sync(&self.0) }
}
impl Directory for Quick {
    fn get_file_handle(&self, p: &Path) -> Result<Arc<dyn FileHandle>, OpenReadError> { self.inner.get_file_handle(p) }
    fn delete(&self, p: &Path) -> Result<(), DeleteError> { self.inner.delete(p) }
    fn exists(&self, p: &Path) -> Result<bool, OpenReadError> { self.inner.exists(p) }
    fn open_write(&self, p: &Path) -> Result<WritePtr, OpenWriteError> {
        let f = OpenOptions::new().write(true).create_new(true).open(self.root.join(p)).map_err(|e| match e.kind() {
            io::ErrorKind::AlreadyExists => OpenWriteError::FileAlreadyExists(p.into()),
            _ => OpenWriteError::wrap_io_error(e, p.into()),
        })?;
        Ok(BufWriter::new(Box::new(Out(f))))
    }
    fn atomic_read(&self, p: &Path) -> Result<Vec<u8>, OpenReadError> { self.inner.atomic_read(p) }
    fn atomic_write(&self, p: &Path, data: &[u8]) -> io::Result<()> {
        // An index that was closed may still end a merge while the next one is
        // open, so each write has a name of its own.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let to = self.root.join(p);
        let tmp = to.with_extension(format!("{}-{}.tmp", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let write = || { let mut f = File::create(&tmp)?; f.write_all(data)?; sync(&f)?; std::fs::rename(&tmp, to) };
        write().inspect_err(|_| { let _ = std::fs::remove_file(&tmp); })
    }
    fn sync_directory(&self) -> io::Result<()> { sync(&File::open(&self.root)?) }
    fn acquire_lock(&self, l: &Lock) -> Result<DirectoryLock, LockError> { self.inner.acquire_lock(l) }
    fn watch(&self, c: WatchCallback) -> tantivy::Result<WatchHandle> { self.inner.watch(c) }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// As when a project is opened again while the last one still ends a merge.
    #[test]
    fn two_open_directories_do_not_take_each_others_files() {
        let d = tempfile::tempdir().unwrap();
        std::thread::scope(|s| for n in 0..4 {
            let q = Quick::open(d.path()).unwrap();
            s.spawn(move || for _ in 0..200 { q.atomic_write(Path::new("a.json"), &[n; 50]).unwrap(); });
        });
        let left: Vec<_> = std::fs::read_dir(d.path()).unwrap().map(|f| f.unwrap().file_name()).collect();
        assert_eq!(left, ["a.json"]);
    }
}
