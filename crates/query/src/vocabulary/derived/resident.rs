//! Reuse completed indexes within one graph epoch.
use super::{IndexRows, Mutex, Setting};
use aperture_model::{BlobId, Result};
/// Keep the completed indexes of a few graph-only definitions. The engine
/// discards this memo with the graph, so offsets cannot outlive the snapshot.
/// Never cache an error, a cancelled evaluation or a current-only input.
struct Resident {
    epoch: u64,
    key: BlobId,
    rows: IndexRows,
    owners: usize,
}
type Hot = Mutex<Option<Resident>>;

pub(super) fn get_or_compute(
    s: &Setting,
    key: BlobId,
    name: &str,
    make: impl FnOnce() -> Result<IndexRows>,
) -> Result<IndexRows> {
    let Some(epoch) = s.cx.files.file_epoch(&s.graph).map(|e| e.epoch) else {
        return make();
    };
    let slot = s.cx.kept(&format!("derived-rows-{}", key.0[0] % 4), || {
        Ok(Hot::default())
    })?;
    s.cx.progress.check()?;
    if let Some(hit) = slot
        .lock()
        .unwrap()
        .as_ref()
        .filter(|v| v.key == key && v.epoch == epoch)
    {
        if s.cx.params.bool("explain") {
            s.note(format!(
                "{}: {} reused, 0 recomputed (resident graph, 0 shards read)",
                name, hit.owners
            ));
        }
        return Ok(hit.rows.clone());
    }
    let rows = make()?;
    if rows.len().saturating_mul(256) <= s.cx.config.limits.share(2) {
        let owners = rows.owners().unwrap_or_else(|| rows.len());
        s.cx.progress.check()?;
        *slot.lock().unwrap() = Some(Resident {
            epoch,
            key,
            rows: rows.clone(),
            owners,
        });
    }
    Ok(rows)
}
