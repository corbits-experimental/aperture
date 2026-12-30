//! Selective materialization of pure projections of indexed file facts.
//! The immutable content key includes the extractor and producer contracts.
//! The snapshot's path -> content map supplies all owners, including copies.
use super::Engine;
use aperture_model::{Assertion, Error, PredicateBatch, Progress, Result, stable_hash};
use aperture_module_api::FileProjection;
use aperture_store_api::FactKey;
use serde_json::Value;
use std::collections::BTreeMap;

impl Engine {
    pub(crate) fn projected(
        &self,
        p: FileProjection<'_>,
        progress: &Progress,
    ) -> Result<PredicateBatch> {
        p.schema.validate()?;
        let Some(sort) = p.schema.value else {
            return Err(Error::invalid("file projection requires a scalar"));
        };
        if p.schema.key != ["file"]
            || !p.schema.fields.is_empty()
            || !p.schema.structured.is_empty()
        {
            return Err(Error::invalid(
                "file projection requires a file key and no extra fields",
            ));
        }
        let contract = serde_json::to_vec(&(
            "file-projection-1",
            p.schema,
            p.producer_version,
            &p.params.0,
        ))
        .map_err(|e| Error::invalid(e.to_string()))?;
        let salt = stable_hash(&contract);
        let mut owners = BTreeMap::<FactKey, Vec<String>>::new();
        let generation = {
            let state = self.state.read().unwrap();
            for f in &state.saved.files {
                if let Some(extractor) = f.key {
                    owners
                        .entry(FactKey {
                            blob: f.blob,
                            extractor,
                        })
                        .or_default()
                        .push(f.path.clone());
                }
            }
            state.saved.generation
        };
        let base: Vec<_> = owners.keys().copied().collect();
        let keys: Vec<_> = base.iter().map(|k| crate::facts::beside(k, salt)).collect();
        let store = &self.stores.facts;
        let mut values = vec![None; base.len()];
        for (start, part) in keys.chunks(512).enumerate() {
            progress.check()?;
            for (i, bytes) in store.get_many(part)?.into_iter().enumerate() {
                let at = start * 512 + i;
                let Some((tag, v)) =
                    bytes.and_then(|b| serde_json::from_slice::<(u64, Value)>(&b).ok())
                else {
                    continue;
                };
                if tag == salt && sort.accepts(&v) {
                    values[at] = Some(v);
                }
            }
        }
        let missing: Vec<_> = values
            .iter()
            .enumerate()
            .filter_map(|(i, v)| v.is_none().then_some(i))
            .collect();
        let mut writes = Vec::with_capacity(missing.len());
        for part in missing.chunks(32) {
            progress.check()?;
            let facts = self.facts(&part.iter().map(|&i| base[i]).collect::<Vec<_>>())?;
            for (&i, facts) in part.iter().zip(facts) {
                let facts = facts.ok_or_else(|| {
                    Error::invalid(format!("no indexed facts for {}", owners[&base[i]][0]))
                })?;
                let v = (p.compute)(&facts, p.params);
                if !sort.accepts(&v) {
                    return Err(Error::invalid(format!(
                        "wrong value type for {}",
                        p.schema.name
                    )));
                }
                writes.push((
                    keys[i],
                    serde_json::to_vec(&(salt, &v)).map_err(|e| Error::invalid(e.to_string()))?,
                ));
                values[i] = Some(v);
            }
        }
        let mut rows = vec![];
        for ((key, paths), value) in owners.into_iter().zip(values) {
            let value = value.ok_or_else(|| Error::invalid("incomplete predicate projection"))?;
            for path in paths {
                let mut row = Assertion::new(vec![path], value.clone());
                row.evidence.insert(key.blob.to_string());
                rows.push(row);
            }
        }
        progress.check()?;
        if generation != self.state.read().unwrap().saved.generation {
            return Err(Error::invalid(
                "index changed during predicate evaluation; retry the query",
            ));
        }
        // One atomic batch. A failed computation never publishes a prefix.
        store.put_many(&writes)?;
        Ok(PredicateBatch::complete(
            format!(
                "indexed source files; {} cached, {} recomputed blobs",
                base.len() - missing.len(),
                missing.len()
            ),
            rows,
        ))
    }
}
