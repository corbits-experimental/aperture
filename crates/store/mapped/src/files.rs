//! The parts of a sheet as files of one directory.

use aperture_model::{Result, sheet::{Append, Bytes, Held, Place, Space}};
use aperture_store_api::Aside;
use memmap2::{Mmap, MmapMut};
use rayon::prelude::*;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::sync::Arc;

pub struct Files { dir: PathBuf, memory: usize }
struct Mapped(Option<Mmap>);
// SAFETY: a finished part is never written again, only removed, which leaves
// a mapping as it is. The directory is the program's own.
unsafe impl Held for Mapped { fn bytes(&self) -> &[u8] { self.0.as_deref().unwrap_or_default() } }

fn map(f: &File) -> Result<Bytes> {
    if f.metadata()?.len() == 0 { return Ok(Arc::new(Mapped(None))); }
    // SAFETY: see `Mapped`.
    Ok(Arc::new(Mapped(Some(unsafe { Mmap::map(f)? }))))
}
/// To the drive, without waiting for the drive's own cache: a lost cache of
/// the index is rebuilt, and a flush of the drive takes many times as long.
pub fn sync(f: &File) -> std::io::Result<()> {
    // SAFETY: the descriptor is open.
    if unsafe { libc::fsync(f.as_raw_fd()) } == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

impl Files {
    /// `memory` is for writing; see [`Place::memory`].
    pub fn new(dir: PathBuf, memory: usize) -> Files { Files { dir, memory } }
    pub fn open(&self, part: &str) -> Result<Bytes> { map(&File::open(self.dir.join(part))?) }
    fn make(&self, part: &str) -> std::io::Result<File> { File::options().read(true).write(true).create(true).truncate(true).open(self.dir.join(part)) }
    /// See that all of it reaches the drive.
    pub fn settle(&self) -> Result<()> {
        let all: Vec<PathBuf> = std::fs::read_dir(&self.dir)?.map(|f| Ok(f?.path())).collect::<Result<_>>()?;
        all.par_iter().try_for_each(|f| Ok(sync(&File::open(f)?)?))
    }
}
struct Growing(BufWriter<File>);
impl Append for Growing {
    fn add(&mut self, b: &[u8]) -> Result<()> { Ok(self.0.write_all(b)?) }
    fn done(self: Box<Self>) -> Result<Bytes> { map(&self.0.into_inner().map_err(|e| e.into_error())?) }
}
struct Filling(Option<MmapMut>);
impl Space for Filling {
    fn bytes(&mut self) -> &mut [u8] { match &mut self.0 { Some(m) => m, None => bytemuck::cast_slice_mut::<u64, u8>(&mut []) } }
    fn done(self: Box<Self>) -> Result<Bytes> {
        Ok(Arc::new(Mapped(match self.0 { Some(m) => { m.flush_async()?; Some(m.make_read_only()?) } None => None })))
    }
}
impl Place for Files {
    fn memory(&self) -> usize { self.memory }
    fn append(&self, part: &'static str) -> Result<Box<dyn Append>> { Ok(Box::new(Growing(BufWriter::with_capacity(1 << 20, self.make(part)?)))) }
    fn space(&self, part: &'static str, n: usize) -> Result<Box<dyn Space>> {
        let f = self.make(part)?;
        f.set_len(n as u64)?;
        // SAFETY: nobody else knows of the file yet.
        Ok(Box::new(Filling(if n == 0 { None } else { Some(unsafe { MmapMut::map_mut(&f)? }) })))
    }
    fn drop_part(&self, part: &'static str) { let _ = std::fs::remove_file(self.dir.join(part)); }
}

/// Files without a name: the system takes their memory back when it is short
/// and removes them when no one has them any more.
pub struct Nameless { dir: PathBuf }
impl Nameless { pub fn new(dir: PathBuf) -> Nameless { Nameless { dir } } }
/// Less than this is not worth a file.
const SMALL: usize = 1 << 20;
impl Aside for Nameless {
    fn keep(&self, words: Vec<u32>) -> Result<Bytes> {
        let all: &[u8] = bytemuck::cast_slice(&words);
        if all.len() < SMALL { return Ok(Arc::new(words)); }
        let mut f = tempfile::tempfile_in(&self.dir)?;
        f.write_all(all)?;
        map(&f)
    }
}
