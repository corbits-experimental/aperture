//! Annotations as append-only JSON lines: diffable, reviewable, committable.

use aperture_model::*;
use aperture_store_api::*;
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::Mutex;

pub struct FileAnnotations { path: PathBuf, lock: Mutex<()> }
impl FileAnnotations {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        FileAnnotations { path: path.into(), lock: Mutex::new(()) }
    }
}
impl AnnotationLog for FileAnnotations {
    fn append(&self, entry: &AnnotationEntry) -> Result<()> {
        let _g = self.lock.lock().unwrap();
        if let Some(d) = self.path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let mut f = std::fs::OpenOptions::new().create(true).read(true).append(true).open(&self.path)?;
        let mut line = Vec::new();
        // A crash may have left a partial last line; start on a fresh one.
        if f.metadata()?.len() > 0 {
            f.seek(SeekFrom::End(-1))?;
            let mut last = [0u8];
            f.read_exact(&mut last)?;
            if last[0] != b'\n' {
                line.push(b'\n');
            }
        }
        serde_json::to_writer(&mut line, entry).map_err(|e| Error::backend("annotations", e))?;
        line.push(b'\n');
        f.write_all(&line)?;
        f.sync_data()?;
        Ok(())
    }
    fn load(&self) -> Result<Vec<Annotation>> {
        let _g = self.lock.lock().unwrap();
        let text = match std::fs::read(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(e.into()),
        };
        // Unreadable lines (a torn write, a merge conflict marker) lose only
        // themselves.
        let mut m = BTreeMap::new();
        for line in String::from_utf8_lossy(&text).lines() {
            match serde_json::from_str(line) {
                Ok(AnnotationEntry::Put(a)) => { m.insert(a.id.clone(), a); }
                Ok(AnnotationEntry::Remove { id }) => { m.remove(&id); }
                Err(_) => {}
            }
        }
        Ok(m.into_values().collect())
    }
}
