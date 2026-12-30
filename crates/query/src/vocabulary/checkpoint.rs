//! Bounded on-disk envelope shared by owner partitions and complete joins.
//! The codec knows neither the evaluator nor the underlying store.
use aperture_model::BlobId;
use postcard::{Error, Result, ser_flavors::Flavor};
use serde::{Serialize, de::DeserializeOwned};

const PREFIX: usize = 40;
pub(super) const MAX_SHARD: usize = 8 << 20;

pub(super) fn payload(data: &[u8], contract: BlobId) -> Option<&[u8]> {
    if data.len() > MAX_SHARD
        || data.get(20..PREFIX)? != contract.0
        || data[..20] != BlobId::of(&data[20..]).0
    {
        return None;
    }
    Some(&data[PREFIX..])
}

pub(super) fn decode<T: DeserializeOwned>(data: &[u8], contract: BlobId) -> Option<T> {
    let (value, []) = postcard::take_from_bytes(payload(data, contract)?).ok()? else {
        return None;
    };
    Some(value)
}

// A growing slice serializer would replay the entire prefix on each resize.
// Stream once, without letting a large collection exceed the caller's budget.
struct Bounded {
    bytes: Vec<u8>,
    limit: usize,
}
impl Bounded {
    #[inline]
    fn reserve(&mut self, n: usize) -> Result<()> {
        if n > self.limit - self.bytes.len() {
            return Err(Error::SerializeBufferFull);
        }
        if n > self.bytes.capacity() - self.bytes.len() {
            let target = (self.bytes.capacity() * 2)
                .max(self.bytes.len() + n)
                .min(self.limit);
            self.bytes.reserve_exact(target - self.bytes.len());
        }
        Ok(())
    }
}
impl Flavor for Bounded {
    type Output = Vec<u8>;
    #[inline]
    fn try_push(&mut self, data: u8) -> Result<()> {
        self.reserve(1)?;
        self.bytes.push(data);
        Ok(())
    }
    #[inline]
    fn try_extend(&mut self, data: &[u8]) -> Result<()> {
        self.reserve(data.len())?;
        self.bytes.extend_from_slice(data);
        Ok(())
    }
    fn finalize(mut self) -> Result<Vec<u8>> {
        let checksum = BlobId::of(&self.bytes[20..]);
        self.bytes[..20].copy_from_slice(&checksum.0);
        Ok(self.bytes)
    }
}
pub(super) fn encode(value: &impl Serialize, contract: BlobId, limit: usize) -> Option<Vec<u8>> {
    let limit = limit.min(MAX_SHARD);
    if limit <= PREFIX {
        return None;
    }
    let mut bytes = Vec::with_capacity(limit.min(4096));
    bytes.extend_from_slice(&[0; 20]);
    bytes.extend_from_slice(&contract.0);
    postcard::serialize_with_flavor(value, Bounded { bytes, limit }).ok()
}

#[cfg(test)]
mod tests {
    use super::{BlobId, decode, encode};
    #[test]
    fn bounded_single_pass_matches_previous_format() {
        use std::cell::Cell;
        let calls = Cell::new(0);
        struct Once<'a>(&'a Cell<usize>);
        impl serde::Serialize for Once<'_> {
            fn serialize<S: serde::Serializer>(
                &self,
                s: S,
            ) -> std::result::Result<S::Ok, S::Error> {
                self.0.set(self.0.get() + 1);
                s.serialize_bytes(&[9; 32000])
            }
        }
        let contract = BlobId::of(b"example");
        let bytes = encode(&Once(&calls), contract, 65536).unwrap();
        assert_eq!(calls.get(), 1);
        let data = vec![9u8; 32000];
        assert_eq!(&bytes[40..], postcard::to_stdvec(&data).unwrap());
        assert_eq!(decode::<Vec<u8>>(&bytes, contract), Some(data.clone()));
        assert_eq!(encode(&data, contract, bytes.len()).unwrap(), bytes);
        assert!(encode(&data, contract, bytes.len() - 1).is_none());
        assert!(decode::<u8>(&bytes, contract).is_none());
        assert!(decode::<Vec<u8>>(&bytes[..39], contract).is_none());
    }
}
