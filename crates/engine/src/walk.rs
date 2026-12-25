use crate::Engine;
use aperture_model::*;
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Seen { pub path: String, pub size: u64, pub mtime: i64 }

/// Is `p` the path `dir`, or something below it?
pub(crate) fn within(p: &str, dir: &str) -> bool { p.strip_prefix(dir).is_some_and(|r| r.is_empty() || r.starts_with('/')) }

impl Engine {
    /// The files below `paths` as they are now, by the same rules as a full
    /// walk: only directories leading to them are visited.
    pub(crate) fn walk_some(&self, paths: &[String]) -> Result<Vec<Seen>> { self.walk(Some(paths)) }
    /// Every file that ignore rules allow, sorted.
    pub(crate) fn walk_all(&self) -> Result<Vec<Seen>> { self.walk(None) }
    fn walk(&self, only: Option<&[String]>) -> Result<Vec<Seen>> {
        let mut o = ignore::overrides::OverrideBuilder::new(&self.root);
        for i in &self.config.ignore {
            o.add(&format!("!{i}")).map_err(|e| Error::invalid(format!("ignore pattern {i}: {e}")))?;
        }
        let o = o.build().map_err(|e| Error::invalid(e.to_string()))?;
        let out = Mutex::new(Vec::new());
        let (top, few) = (self.root.clone(), only.is_some());
        let only = only.map(|o| o.to_vec());
        let w = ignore::WalkBuilder::new(&self.root)
            .hidden(false).require_git(false).overrides(o)
            .filter_entry(move |e| {
                if matches!(e.file_name().to_str(), Some(".git" | ".aperture" | "node_modules")) { return false; }
                let Some(only) = &only else { return true };
                let Some(p) = e.path().strip_prefix(&top).ok().and_then(|p| p.to_str()) else { return true };
                p.is_empty() || only.iter().any(|o| within(p, o) || within(o, p))
            })
            .threads(if few { 1 } else { std::thread::available_parallelism().map_or(4, |n| n.get()).min(12) })
            .build_parallel();
        struct Batch<'a>(Vec<Seen>, &'a Mutex<Vec<Seen>>);
        impl Drop for Batch<'_> {
            fn drop(&mut self) { self.1.lock().unwrap().append(&mut self.0); }
        }
        w.run(|| {
            let mut b = Batch(Vec::new(), &out);
            let root = &self.root;
            Box::new(move |e| {
                if let Ok(e) = e && e.file_type().is_some_and(|t| t.is_file())
                    && let Ok(m) = e.metadata()
                    && let Some(p) = e.path().strip_prefix(root).ok().and_then(|p| p.to_str())
                {
                    let mtime = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as i64);
                    b.0.push(Seen { path: p.replace('\\', "/"), size: m.len(), mtime });
                }
                ignore::WalkState::Continue
            })
        });
        let mut v = out.into_inner().unwrap();
        v.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(v)
    }
}
