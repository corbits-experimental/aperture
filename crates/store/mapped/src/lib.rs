//! The graph as files that are mapped into memory. Opening reads nothing;
//! questions touch the pages they need, and the system takes pages back when
//! memory is short, so the graph may be larger than memory.
//!
//! `sheet/CURRENT` names a directory with one file for each part, which never
//! change, and a log of the edits since. Once the log is long, everything is
//! written anew beside it.

mod files;

use aperture_model::{limits::Limit, sheet::Sheet, *};
use aperture_store_api::*;
pub use files::Nameless;
use files::Files;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// See [`aperture_model::limits`].
pub const LIMITS: &[&Limit] = &[&LOG];
const LOG: Limit = Limit::new("graph_log_percent", 12, "Edited rows, as a part of all rows, with which the graph's files are written anew.").within(0, 1_000);
/// A small graph is not worth writing anew for a few edits.
const FEW: usize = 50_000;

/// Part of the memory for what [`Place::memory`](aperture_model::sheet::Place::memory) says.
const STRINGS: u64 = 10;

pub struct MappedGraph { dir: PathBuf, percent: usize, memory: usize, now: RwLock<Now> }
struct Now { number: u64, log: Option<File>, graph: CodeGraph }

fn bad(e: impl std::fmt::Display) -> Error { Error::backend("graph", e) }

impl MappedGraph {
    pub fn open(dir: &Path, limits: &Limits) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let me = MappedGraph { dir: dir.into(), percent: limits.size(&LOG), memory: limits.share(STRINGS), now: RwLock::new(Now { number: 0, log: None, graph: CodeGraph::default() }) };
        let Ok(name) = std::fs::read_to_string(dir.join("CURRENT")) else { return Ok(me) };
        let number = name.parse().map_err(bad)?;
        let place = Files::new(me.of(number), me.memory);
        let mut graph = CodeGraph::from(Sheet::open(&|p| place.open(p))?);
        let log = std::fs::read(me.of(number).join("log"))?;
        let mut rest = &log[..];
        while !rest.is_empty() {
            let part = |a: usize, b: usize| rest.get(a..b).ok_or_else(|| bad("the log of edits ends early"));
            let n = u64::from_le_bytes(part(0, 8)?.try_into().expect("eight bytes")) as usize;
            let body = part(16, n.checked_add(16).ok_or_else(|| bad("the log of edits is damaged"))?)?;
            if stable_hash(body).to_le_bytes() != part(8, 16)? { return Err(bad("the log of edits is damaged")); }
            graph.apply(&postcard::from_bytes(body).map_err(bad)?);
            rest = &rest[16 + n..];
        }
        let log = Some(File::options().append(true).open(me.of(number).join("log"))?);
        *me.now.write().unwrap() = Now { number, log, graph };
        me.sweep(number);
        Ok(me)
    }
    fn of(&self, number: u64) -> PathBuf { self.dir.join(format!("g{number}")) }
    /// Remove what a crash or an earlier graph left. Whoever still has it
    /// mapped keeps it.
    fn sweep(&self, keep: u64) {
        for f in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let n = f.file_name();
            if n.to_str().and_then(|n| n.strip_prefix('g')).and_then(|n| n.parse::<u64>().ok()).is_some_and(|n| n != keep) { let _ = std::fs::remove_dir_all(f.path()); }
        }
    }
    /// Write a graph beside the current one, then make it the current one.
    fn replace(&self, now: &mut Now, write: impl FnOnce(&Files) -> Result<Sheet>) -> Result<()> {
        let number = now.number + 1;
        let dir = self.of(number);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        let place = Files::new(dir.clone(), self.memory);
        let sheet = write(&place)?;
        let log = File::options().append(true).create(true).open(dir.join("log"))?;
        place.settle()?;
        let tmp = self.dir.join("CURRENT.tmp");
        std::fs::write(&tmp, number.to_string())?;
        std::fs::rename(tmp, self.dir.join("CURRENT"))?;
        *now = Now { number, log: Some(log), graph: sheet.into() };
        self.sweep(number);
        Ok(())
    }
}

impl GraphStore for MappedGraph {
    fn capabilities(&self) -> GraphCapabilities { GraphCapabilities { name: "mapped", persistent: true, remote: false, raw_dialect: None, at_hand: true } }
    fn fill(&self, files: &mut dyn Iterator<Item = Batch>) -> Result<()> {
        self.replace(&mut self.now.write().unwrap(), |place| Sheet::write(place, files))
    }
    fn apply(&self, d: &GraphDelta) -> Result<()> {
        let mut now = self.now.write().unwrap();
        let Some(log) = &mut now.log else {
            self.replace(&mut now, |place| Sheet::write(place, &mut std::iter::empty()))?;
            drop(now);
            return self.apply(d);
        };
        let body = postcard::to_allocvec(d).map_err(bad)?;
        let mut entry = (body.len() as u64).to_le_bytes().to_vec();
        entry.extend(stable_hash(&body).to_le_bytes());
        entry.extend(body);
        log.write_all(&entry)?;
        files::sync(log)?;
        now.graph.apply(d);
        if now.graph.loose() > FEW.max(now.graph.settled() / 100 * self.percent) {
            let old = now.graph.clone();
            self.replace(&mut now, |place| old.write(place))?;
        }
        Ok(())
    }
    fn graph(&self) -> Result<CodeGraph> { Ok(self.now.read().unwrap().graph.clone()) }
    fn nodes(&self, q: &NodeQuery) -> Result<Vec<NodeRow>> { Ok(answer::nodes(&self.now.read().unwrap().graph, q)) }
    fn edges(&self, q: &EdgeQuery) -> Result<Vec<EdgeRow>> { Ok(answer::edges(&self.now.read().unwrap().graph, q)) }
    fn edges_of_file(&self, path: &str) -> Result<Vec<EdgeRow>> { Ok(self.now.read().unwrap().graph.written_in(path).map(|e| e.row()).collect()) }
    fn all_edges(&self) -> Result<Vec<EdgeRow>> { Ok(self.now.read().unwrap().graph.all_edges().map(|e| e.row()).collect()) }
    fn clear(&self) -> Result<()> { self.fill(&mut std::iter::empty()) }
}
