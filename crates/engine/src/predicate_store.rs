//! Map logical predicate slots to physical keys and atomic store operations.
use super::Engine;
use aperture_model::{BlobId, Result};
use aperture_module_api::PredicateSlot;
use aperture_store_api::FactKey;
impl Engine {
    pub(super) fn predicate_shards(
        &self,
        slot: PredicateSlot,
        shards: &[u8],
    ) -> Result<Vec<Option<Vec<u8>>>> {
        self.stores.facts.get_many(
            &shards
                .iter()
                .map(|&n| cache_key(slot, n))
                .collect::<Vec<_>>(),
        )
    }
    pub(super) fn publish_predicate(
        &self,
        slot: PredicateSlot,
        data: Vec<(u8, Vec<u8>)>,
    ) -> Result<()> {
        self.stores.facts.put_many(
            &data
                .into_iter()
                .map(|(n, b)| (cache_key(slot, n), b))
                .collect::<Vec<_>>(),
        )
    }
}
/// Derived shards have their own namespace. A reader migration may drop
/// these replaceable entries; the embedded contract verifies every read.
fn cache_key(slot: PredicateSlot, shard: u8) -> FactKey {
    let slot = match slot {
        PredicateSlot::Batch(n) => 64 + n % 128,
        PredicateSlot::Definition(n) => n % 64,
    };
    FactKey {
        blob: BlobId::of(&[b"aperture-derived".as_slice(), &[slot, shard]].concat()),
        extractor: 0x4452_5644_0000_0001,
    }
}
