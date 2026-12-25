//! Metric history on tsink.

use aperture_model::*;
use aperture_store_api::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use tsink::{DataPoint, Database, Label, Row};

fn err(e: impl std::fmt::Display) -> Error {
    Error::backend("tsink", e)
}
const LABEL: &str = "series";

/// Opened on first use: most commands never ask for history, and closing even
/// an unused database takes a third of a second.
pub struct TsinkMetrics { dir: PathBuf, db: RwLock<Option<Database>> }
impl TsinkMetrics {
    pub fn open(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        Ok(TsinkMetrics { dir: dir.into(), db: RwLock::new(None) })
    }
    fn with<T>(&self, f: impl FnOnce(&Database) -> Result<T>) -> Result<T> {
        if self.db.read().unwrap().is_none() {
            let mut g = self.db.write().unwrap();
            if g.is_none() { *g = Some(self.start()?); }
        }
        f(self.db.read().unwrap().as_ref().ok_or_else(|| err("closed"))?)
    }
    /// A damaged history starts empty: `backfill` measures it again.
    fn start(&self) -> Result<Database> {
        if let Ok(d) = Database::open(&self.dir) { return Ok(d); }
        std::fs::remove_dir_all(&self.dir)?;
        std::fs::create_dir_all(&self.dir)?;
        Database::open(&self.dir).map_err(err)
    }
}
impl Drop for TsinkMetrics {
    fn drop(&mut self) {
        if let Some(db) = self.db.write().unwrap().take() {
            let _ = db.close();
        }
    }
}
/// tsink keeps every distinct value written at one time and drops exact
/// repeats, so writing 1, 2, 1 would read back as 2. Each value therefore
/// carries a write sequence, and the highest one wins.
fn encode(seq: u64, v: f64) -> Vec<u8> {
    [seq.to_be_bytes(), v.to_be_bytes()].concat()
}
fn latest(points: Vec<DataPoint>) -> Vec<(i64, f64)> {
    let mut out: Vec<(i64, u64, f64)> = Vec::with_capacity(points.len());
    for p in points {
        let Some(b) = p.value_as_bytes().filter(|b| b.len() == 16) else { continue };
        let seq = u64::from_be_bytes(b[..8].try_into().unwrap());
        let v = f64::from_be_bytes(b[8..].try_into().unwrap());
        match out.last_mut() {
            Some(l) if l.0 == p.timestamp => if seq >= l.1 { *l = (l.0, seq, v) },
            _ => out.push((p.timestamp, seq, v)),
        }
    }
    out.into_iter().map(|(t, _, v)| (t, v)).collect()
}
/// Strictly increasing within the process and, by the clock, across restarts.
fn next_seq() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    LAST.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |l| Some(now.max(l + 1))).map_or(now, |l| now.max(l + 1))
}
impl MetricStore for TsinkMetrics {
    fn write(&self, points: &[MetricPoint]) -> Result<()> {
        // Keep only the last of repeated points within this batch.
        let mut keep: HashMap<(&str, &str, i64), f64> = HashMap::with_capacity(points.len());
        for p in points {
            keep.insert((&p.metric, &p.series, p.time), p.value);
        }
        let seq = next_seq();
        let rows: Vec<Row> = keep.into_iter()
            .map(|((m, s, t), v)| Row::with_labels(m, vec![Label::new(LABEL, s)], DataPoint::new(t, encode(seq, v)))).collect();
        self.with(|db| rows.chunks(50_000).try_for_each(|c| db.insert_batch(c)).map_err(err))
    }
    fn series(&self, metric: &str, series: &str) -> Result<Vec<(i64, f64)>> {
        self.with(|db| {
            let l = [Label::new(LABEL, series)];
            Ok(latest(db.query(metric).labels(&l).range(i64::MIN..i64::MAX).collect().map_err(err)?))
        })
    }
    fn scan(&self, metric: &str, from: i64, to: i64) -> Result<Vec<(String, Vec<(i64, f64)>)>> {
        if from >= to { return Ok(vec![]); }
        self.with(|db| {
            let mut out: Vec<_> = db.read_metric(metric, from..to).map_err(err)?.into_iter().filter_map(|s| {
                let name = s.series.labels.iter().find(|l| l.name == LABEL)?.value.clone();
                Some((name, latest(s.points)))
            }).filter(|(_, p)| !p.is_empty()).collect();
            out.sort_by(|a, b| a.0.cmp(&b.0));
            Ok(out)
        })
    }
    /// tsink's range deletes also hide later writes, so clearing starts afresh.
    fn clear(&self) -> Result<()> {
        let mut g = self.db.write().unwrap();
        if let Some(db) = g.take() {
            db.close().map_err(err)?;
        }
        std::fs::remove_dir_all(&self.dir)?;
        std::fs::create_dir_all(&self.dir)?;
        *g = Some(Database::open(&self.dir).map_err(err)?);
        Ok(())
    }
}
