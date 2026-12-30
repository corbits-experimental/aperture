//! Persistent batches for producers with an exhaustive input contract.
//! The contract is re-established on every request, including after restart.
//! Inputs themselves (which can include plugin data) are never written.
use crate::*;

impl AnalysisContext<'_> {
    pub fn cached_batch<T: serde::Serialize>(
        &self,
        schema: &PredicateSchema,
        inputs: &T,
        compute: impl FnOnce() -> Result<PredicateBatch>,
    ) -> Result<PredicateBatch> {
        self.progress.check()?;
        schema.validate()?;
        // Hash the serialized contract in fixed-sized blocks. Large plugin
        // requests already contain their data; avoid duplicating it in memory.
        let mut identity = Identity::default();
        serde_json::to_writer(
            &mut identity,
            &(
                "predicate-inputs-v2",
                self.id,
                schema,
                &self.params.0,
                inputs,
            ),
        )
        .map_err(|e| Error::invalid(e.to_string()))?;
        let key = identity.finish();
        let slot = PredicateSlot::Batch(key.0[0]);
        let shard = key.0[1] % 4;
        let limit = self.config.limits.share(2).min(8 << 20);
        if let Some(Some(bytes)) = self.files.predicate_shards(slot, &[shard])?.pop()
            && bytes.len() <= limit
            && bytes.get(..20) == Some(&key.0[..])
            && let Some(payload) = bytes.get(40..)
            && bytes[20..40] == BlobId::of(payload).0
            && let Ok(batch) = serde_json::from_slice::<PredicateBatch>(payload)
            && let Ok(mut batch) = batch.checked(schema)
        {
            self.progress.check()?;
            batch.reused = true;
            return Ok(batch);
        }
        let batch = compute()?.checked(schema)?;
        self.progress.check()?;
        let mut bytes = Vec::from(key.0);
        bytes.resize(40, 0);
        // Stop serialization at the cache budget, without restricting answers.
        let mut writer = Limited {
            bytes: &mut bytes,
            limit,
        };
        if serde_json::to_writer(&mut writer, &batch).is_ok() {
            let checksum = BlobId::of(&bytes[40..]);
            bytes[20..40].copy_from_slice(&checksum.0);
            self.progress.check()?;
            self.files.publish_predicate(slot, vec![(shard, bytes)])?;
        }
        Ok(batch)
    }
}
struct Limited<'a> {
    bytes: &'a mut Vec<u8>,
    limit: usize,
}
impl std::io::Write for Limited<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if buf.len() > self.limit.saturating_sub(self.bytes.len()) {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[derive(Default)]
struct Identity {
    block: Vec<u8>,
    hashes: Vec<u8>,
}
impl Identity {
    fn flush_block(&mut self) {
        self.hashes.extend_from_slice(&BlobId::of(&self.block).0);
        self.block.clear();
    }
    fn finish(mut self) -> BlobId {
        self.flush_block();
        BlobId::of(&self.hashes)
    }
}
impl std::io::Write for Identity {
    fn write(&mut self, mut bytes: &[u8]) -> std::io::Result<usize> {
        let n = bytes.len();
        const BLOCK: usize = 65536;
        while !bytes.is_empty() {
            let size = bytes.len().min(BLOCK - self.block.len());
            self.block.extend_from_slice(&bytes[..size]);
            bytes = &bytes[size..];
            if self.block.len() == BLOCK {
                self.flush_block();
            }
        }
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
