//! Checked serialization and transactional publication of changed partitions.
use super::{
    BlobId, FactsView, Groups, MAX_SHARD, PredicateSlot, Progress, Result, SHARDS, bucket,
    partitions::Partitions,
};
/// Publication needs only the storage port, cancellation and the shard budget.
pub(super) struct Store<'a> {
    pub(super) files: &'a dyn FactsView,
    pub(super) progress: &'a Progress,
    pub(super) limit: usize,
}
pub(super) fn load(bytes: &[u8], contract: BlobId) -> Option<Groups> {
    let checksum = BlobId::of(bytes.get(20..)?);
    if bytes.len() > MAX_SHARD || bytes.get(..20)? != checksum.0 || bytes.get(20..40)? != contract.0
    {
        return None;
    }
    postcard::from_bytes(&bytes[40..]).ok()
}

pub(super) fn restore(
    s: Store<'_>,
    slot: u8,
    contract: BlobId,
    budget: &mut usize,
) -> Result<Option<Groups>> {
    let store = s.files;
    let mut prev = Groups::new();
    let shard_ids: Vec<_> = (0..SHARDS).collect();
    for part in shard_ids.chunks((*budget / MAX_SHARD).clamp(1, 8)) {
        s.progress.check()?;
        for (&n, bytes) in part
            .iter()
            .zip(store.predicate_shards(PredicateSlot::Definition(slot), part)?)
        {
            let Some(bytes) = bytes else { continue };
            if bytes.len() > MAX_SHARD {
                continue;
            }
            let Some(groups) = load(&bytes, contract) else {
                continue;
            };
            if groups.keys().any(|&id| bucket(id) != n) {
                continue;
            }
            let Some(left) = budget.checked_sub(groups.len() * 128 + bytes.len() * 2) else {
                return Ok(None);
            };
            *budget = left;
            prev.extend(groups);
        }
    }
    Ok(Some(prev))
}
pub(super) fn publish(
    s: Store<'_>,
    slot: u8,
    contract: BlobId,
    next: &Partitions,
    changed: &std::collections::BTreeSet<u8>,
) -> Result<usize> {
    let store = s.files;
    let mut writes = vec![];
    if !changed.is_empty() {
        let max_bytes = MAX_SHARD.min(s.limit);
        if max_bytes <= 40 {
            return Ok(0);
        }
        let mut buf = vec![0; (1 << 20).min(max_bytes) - 40];
        for &n in changed {
            s.progress.check()?;
            let mut bytes = vec![0; 40];
            bytes[20..].copy_from_slice(&contract.0);
            let groups = next.part(n);
            let encoded = loop {
                let capacity = buf.len();
                match postcard::to_slice(&groups, &mut buf) {
                    Ok(bytes) => break Some(bytes),
                    Err(_) if capacity < max_bytes - 40 => {
                        buf.resize((buf.len() * 2).min(max_bytes - 40), 0)
                    }
                    Err(_) => break None,
                }
            };
            let Some(encoded) = encoded else {
                continue;
            };
            bytes.extend_from_slice(encoded);
            let checksum = BlobId::of(&bytes[20..]);
            bytes[..20].copy_from_slice(&checksum.0);
            writes.push((n, bytes));
        }
    }
    let written = writes.len();
    s.progress.check()?;
    if written > 0 {
        store.publish_predicate(PredicateSlot::Definition(slot), writes)?;
    }
    Ok(written)
}
