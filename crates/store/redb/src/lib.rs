//! Persistent fact cache on redb.

use aperture_model::*;
use aperture_store_api::*;
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use std::path::Path;

const FACTS: TableDefinition<&[u8], &[u8]> = TableDefinition::new("facts");
const META: TableDefinition<&str, &[u8]> = TableDefinition::new("meta");
/// Much was dropped since the file was last made smaller.
const ROOMY: &str = "roomy";

pub struct RedbFacts(Database);
fn err(e: impl std::fmt::Display) -> Error {
    Error::backend("fact cache", e)
}
fn key(k: &FactKey) -> [u8; 28] {
    let mut b = [0; 28];
    b[..20].copy_from_slice(&k.blob.0);
    b[20..].copy_from_slice(&k.extractor.to_be_bytes());
    b
}
/// Part of the memory that may be filled with parts of the file.
const CACHE: u64 = 6;
impl RedbFacts {
    pub fn open(path: &Path, limits: &Limits) -> Result<Self> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let mut db = Database::builder().set_cache_size(limits.share(CACHE)).create(path).map_err(err)?;
        let tx = db.begin_write().map_err(err)?;
        tx.open_table(FACTS).map_err(err)?;
        tx.open_table(META).map_err(err)?;
        let roomy = tx.open_table(META).map_err(err)?.remove(ROOMY).map_err(err)?.is_some();
        tx.commit().map_err(err)?;
        // The file only gets smaller while no one else reads it.
        if roomy { db.compact(Default::default()).map_err(err)?; }
        Ok(RedbFacts(db))
    }
}
impl FactStore for RedbFacts {
    fn get_many(&self, keys: &[FactKey]) -> Result<Vec<Option<Vec<u8>>>> {
        let tx = self.0.begin_read().map_err(err)?;
        let t = tx.open_table(FACTS).map_err(err)?;
        keys.iter().map(|k| match t.get(key(k).as_slice()).map_err(err)? {
            // A damaged entry is a cache miss, not a failure.
            Some(v) => Ok(zstd::decode_all(v.value()).ok()),
            None => Ok(None),
        }).collect()
    }
    fn put_many(&self, items: &[(FactKey, Vec<u8>)]) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let mut sorted: Vec<([u8; 28], Vec<u8>)> = Vec::with_capacity(items.len());
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        std::thread::scope(|s| {
            let hs: Vec<_> = items.chunks(items.len().div_ceil(threads)).map(|c| s.spawn(move || {
                c.iter().map(|(k, v)| zstd::encode_all(v.as_slice(), 1).map(|z| (key(k), z))).collect::<std::io::Result<Vec<_>>>()
            })).collect();
            for h in hs {
                sorted.extend(h.join().expect("compression thread")?);
            }
            Ok::<_, Error>(())
        })?;
        sorted.sort();
        let tx = self.0.begin_write().map_err(err)?;
        {
            let mut t = tx.open_table(FACTS).map_err(err)?;
            for (k, v) in &sorted {
                t.insert(k.as_slice(), v.as_slice()).map_err(err)?;
            }
        }
        tx.commit().map_err(err)
    }
    fn meta(&self, name: &str) -> Result<Option<Vec<u8>>> {
        let tx = self.0.begin_read().map_err(err)?;
        let t = tx.open_table(META).map_err(err)?;
        Ok(t.get(name).map_err(err)?.map(|v| v.value().to_vec()))
    }
    fn set_meta(&self, items: &[(&str, &[u8])]) -> Result<()> {
        let tx = self.0.begin_write().map_err(err)?;
        {
            let mut t = tx.open_table(META).map_err(err)?;
            for (k, v) in items {
                t.insert(k, v).map_err(err)?;
            }
        }
        tx.commit().map_err(err)
    }
    fn retain(&self, keep: &dyn Fn(&FactKey) -> bool) -> Result<usize> {
        let tx = self.0.begin_write().map_err(err)?;
        let mut n = 0;
        {
            let mut t = tx.open_table(FACTS).map_err(err)?;
            t.retain(|k, _| {
                let ok = k.len() == 28 && keep(&FactKey {
                    blob: BlobId(k[..20].try_into().unwrap()),
                    extractor: u64::from_be_bytes(k[20..].try_into().unwrap()),
                });
                n += !ok as usize;
                ok
            }).map_err(err)?;
            if n > 0 { tx.open_table(META).map_err(err)?.insert(ROOMY, [].as_slice()).map_err(err)?; }
        }
        tx.commit().map_err(err)?;
        Ok(n)
    }
}
