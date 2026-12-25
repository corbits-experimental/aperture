//! Metric history in DuckDB: one table, open to any SQL client afterwards.

use aperture_model::*;
use aperture_store_api::*;
use duckdb::{Connection, params};
use std::path::Path;
use std::sync::Mutex;

pub struct DuckMetrics(Mutex<Connection>);
fn err(e: impl std::fmt::Display) -> Error { Error::backend("metrics", e) }

impl DuckMetrics {
    pub fn open(file: &Path) -> Result<Self> {
        if let Some(d) = file.parent() { std::fs::create_dir_all(d)?; }
        let c = Connection::open(file).map_err(err)?;
        c.execute_batch("CREATE TABLE IF NOT EXISTS points (metric VARCHAR, series VARCHAR, time BIGINT, value DOUBLE, PRIMARY KEY (metric, series, time));
            CREATE TEMP TABLE incoming (n BIGINT, metric VARCHAR, series VARCHAR, time BIGINT, value DOUBLE);").map_err(err)?;
        Ok(DuckMetrics(Mutex::new(c)))
    }
}
impl MetricStore for DuckMetrics {
    fn write(&self, points: &[MetricPoint]) -> Result<()> {
        if points.is_empty() { return Ok(()); }
        let mut c = self.0.lock().unwrap();
        let tx = c.transaction().map_err(err)?;
        {
            let mut a = tx.appender("incoming").map_err(err)?;
            for (n, p) in points.iter().enumerate() { a.append_row(params![n as i64, p.metric, p.series, p.time, p.value]).map_err(err)?; }
            a.flush().map_err(err)?;
        }
        // The last of repeated points wins.
        tx.execute_batch("INSERT OR REPLACE INTO points SELECT metric, series, time, arg_max(value, n) FROM incoming GROUP BY ALL; DELETE FROM incoming;").map_err(err)?;
        tx.commit().map_err(err)
    }
    fn series(&self, metric: &str, series: &str) -> Result<Vec<(i64, f64)>> {
        let c = self.0.lock().unwrap();
        let mut q = c.prepare_cached("SELECT time, value FROM points WHERE metric = ? AND series = ? ORDER BY time").map_err(err)?;
        q.query_map(params![metric, series], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.collect::<std::result::Result<_, _>>().map_err(err)
    }
    fn scan(&self, metric: &str, from: i64, to: i64) -> Result<Vec<(String, Vec<(i64, f64)>)>> {
        let c = self.0.lock().unwrap();
        let mut q = c.prepare_cached("SELECT series, time, value FROM points WHERE metric = ? AND time >= ? AND time < ? ORDER BY series, time").map_err(err)?;
        let mut rows = q.query(params![metric, from, to]).map_err(err)?;
        let mut out: Vec<(String, Vec<(i64, f64)>)> = vec![];
        while let Some(r) = rows.next().map_err(err)? {
            let (s, p): (String, _) = (r.get(0).map_err(err)?, (r.get(1).map_err(err)?, r.get(2).map_err(err)?));
            match out.last_mut() { Some(l) if l.0 == s => l.1.push(p), _ => out.push((s, vec![p])) }
        }
        Ok(out)
    }
    fn clear(&self) -> Result<()> { self.0.lock().unwrap().execute_batch("DELETE FROM points").map_err(err) }
}
