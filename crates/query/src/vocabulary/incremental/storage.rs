//! Checked serialization and transactional publication of changed partitions.
use super::{
    BlobId, Deserialize, FactsView, Groups, MAX_SHARD, PredicateSlot, Progress, Result, SHARDS,
    Serialize, bucket, partitions::Partitions,
};
pub(super) struct Store<'a> {
    pub(super) files: &'a dyn FactsView,
    pub(super) progress: &'a Progress,
    pub(super) limit: usize,
}

// A slot is replaceable, including by a concurrent reader of a different
// revision. Only this exact set of nonempty partitions may bypass comparison.
const CHECKPOINT: u8 = SHARDS;
fn checkpoint_key(contract: BlobId) -> BlobId {
    BlobId::of(&contract.0)
}
#[derive(Serialize, Deserialize)]
struct Header {
    revision: BlobId,
    parts: Vec<Option<BlobId>>,
    index_bytes: usize,
}
use crate::vocabulary::checkpoint::{decode, encode, payload};
pub(super) fn load(bytes: &[u8], contract: BlobId) -> Option<Groups> {
    decode(bytes, contract)
}
pub(super) fn restore<I: serde::de::DeserializeOwned>(
    s: Store<'_>,
    slot: u8,
    contract: BlobId,
    revision: Option<BlobId>,
    budget: &mut usize,
    reads: &mut usize,
) -> Result<Option<(Partitions, Option<I>)>> {
    let mut parts = Partitions::new();
    let slot = PredicateSlot::Definition(slot);
    let mut checkpoint = None;
    *reads = usize::from(revision.is_some());
    s.progress.check()?;
    // Read the bounded header before allocating the auxiliary indexes.
    if let Some(key) = revision
        && let Some(Some(bytes)) = s.files.predicate_shards(slot, &[CHECKPOINT])?.pop()
        && bytes.len() <= s.limit
        && let Some(data) = payload(&bytes, checkpoint_key(contract))
        && let Ok((header, tail)) = postcard::take_from_bytes::<Header>(data)
        && key == header.revision
        && header.parts.len() == usize::from(SHARDS)
        && header.index_bytes <= s.limit
        && let Some(left) = budget.checked_sub(header.index_bytes)
        && let Ok((indexes, [])) = postcard::take_from_bytes::<I>(tail)
    {
        *budget = left;
        checkpoint = Some((header.parts, indexes));
    }
    let ids: Vec<_> = (0..SHARDS)
        .filter(|&n| {
            checkpoint
                .as_ref()
                .is_none_or(|(hashes, _)| hashes[n as usize].is_some())
        })
        .collect();
    *reads += ids.len();
    for part in ids.chunks((*budget / MAX_SHARD).clamp(1, 8)) {
        s.progress.check()?;
        for (&n, bytes) in part.iter().zip(s.files.predicate_shards(slot, part)?) {
            s.progress.check()?;
            let Some(bytes) = bytes else { continue };
            if bytes.len() > s.limit || bytes.len() > budget.saturating_sub(parts.bytes()) {
                continue;
            }
            let Some(groups) = load(&bytes, contract) else {
                continue;
            };
            if groups.keys().any(|&id| bucket(id) != n) {
                continue;
            }
            if groups.is_empty() {
                continue;
            }
            parts.restore(n, groups);
            parts.hashes[n as usize] = Some(BlobId(bytes[..20].try_into().unwrap()));
            if parts.bytes() > *budget {
                return Ok(None);
            }
        }
    }
    *budget -= parts.bytes();
    let indexes = checkpoint
        .filter(|(hashes, _)| *hashes == parts.hashes)
        .map(|(_, indexes)| indexes);
    Ok(Some((parts, indexes)))
}
pub(super) fn publish(
    s: Store<'_>,
    slot: u8,
    contract: BlobId,
    next: &mut Partitions,
    changed: &std::collections::BTreeSet<u8>,
    checkpoint: Option<(BlobId, usize, impl Serialize)>,
) -> Result<usize> {
    let mut writes = vec![];
    let mut remaining = s.limit;
    for &n in changed {
        s.progress.check()?;
        next.hashes[n as usize] = None;
        if let Some(bytes) = encode(next.part(n), contract, remaining) {
            if !next.part(n).is_empty() {
                next.hashes[n as usize] = Some(BlobId(bytes[..20].try_into().unwrap()));
            }
            remaining = remaining.saturating_sub(bytes.capacity());
            writes.push((n, bytes));
        }
    }
    let written = writes.len();
    s.progress.check()?;
    if let Some((revision, index_bytes, indexes)) = checkpoint
        && index_bytes <= s.limit
        && (0..SHARDS).all(|n| next.part(n).is_empty() == next.hashes[n as usize].is_none())
        && let Some(bytes) = encode(
            &(
                Header {
                    revision,
                    parts: next.hashes.clone(),
                    index_bytes,
                },
                indexes,
            ),
            checkpoint_key(contract),
            remaining,
        )
    {
        writes.push((CHECKPOINT, bytes));
    }
    s.progress.check()?;
    if !writes.is_empty() {
        s.files
            .publish_predicate(PredicateSlot::Definition(slot), writes)?;
    }
    Ok(written)
}
