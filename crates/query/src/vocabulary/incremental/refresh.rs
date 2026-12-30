//! Select the invalidation frontier using the preceding verified snapshot.
use super::{
    Arc, BlobId, Checked, Database, EVALUATOR_VERSION, Groups, NodeKind, PredicateSchema, Recent,
    Resident, Result, Setting, Supplier, Update, entities, partitions::Partitions, reads::Reads,
    reverse::Reverse, store_for,
};
impl Update {
    pub(super) fn prepare(
        s: &Setting,
        q: &Checked,
        schema: &PredicateSchema,
        count: bool,
        reads: &Reads,
        inputs: &[Arc<dyn Supplier>],
        db: &Database,
    ) -> Result<Option<Self>> {
        let mut budget = s.cx.config.limits.share(15).min(256 << 20);
        let contract = BlobId::of(
            format!("local-{EVALUATOR_VERSION}:{schema:?}:{count}:{:?}", q.plan).as_bytes(),
        );
        let slot = contract.0[0] % 64;
        let store = s.cx.files;
        let g = &s.graph;
        let mut epoch = if q.items.iter().all(|(_, k)| k == &["file"]) && reads.import_local(inputs)
        {
            store.file_epoch(g)
        } else {
            None
        };
        // Keep stable groups across edits. Taking the entry transfers ownership
        // to this request; concurrent callers can still validate the disk copy.
        let recent =
            s.cx.kept_by_content::<Recent>(&format!("derived-groups-{}", slot % 4))?;
        let resident = {
            let mut guard = recent.lock().unwrap();
            if guard.as_ref().is_some_and(|v| v.contract == contract) {
                guard.take()
            } else {
                None
            }
        };
        let cached = resident.is_some();
        let mut prev = Groups::new();
        let Resident {
            epoch: prior,
            mut domain,
            parts: resident_parts,
            mut reverse,
            ..
        } = if let Some(entry) = resident {
            budget = budget.saturating_sub(s.cx.config.limits.share(2));
            entry
        } else {
            let Some(groups) = super::storage::restore(store_for(s), slot, contract, &mut budget)?
            else {
                return Ok(None);
            };
            prev = groups;
            Resident {
                epoch: None,
                domain: None,
                contract,
                parts: Partitions::new(),
                reverse: Reverse::default(),
            }
        };
        // A complete resident snapshot can be patched by stable ID. When the
        // graph missed a revision or the cache is incomplete, validate all owners.
        let mut affected = epoch
            .as_ref()
            .and_then(|current| {
                let last = prior?;
                if current.epoch == last {
                    Some(Default::default())
                } else if last.checked_add(1) == Some(current.epoch) {
                    Some(reverse.affected(current.affected.as_deref()?, !reads.reach.is_empty()))
                } else {
                    None
                }
            })
            .filter(|_| cached);
        if let Some(keys) = &mut affected
            && let Some(index) = domain.as_mut()
        {
            index.patch(s, db, reads, keys)?;
        }
        let shared = |i: u32| store.semantics(g.at(i as usize).lang()).shared;
        let mut owners = Vec::new();
        if let Some(keys) = &affected {
            owners.extend(
                keys.iter()
                    .filter_map(|&key| g.idx(key))
                    .filter(|&i| g.at(i).kind == NodeKind::File)
                    .map(|i| i as u32),
            );
            if owners.iter().copied().any(shared) {
                affected = None;
            }
        }
        let sparse = affected.is_some();
        if !sparse {
            domain = None;
            owners = entities::domain(s, &schema.key[0]);
            if epoch.is_some() && owners.iter().copied().any(shared) {
                epoch = None;
            }
        }
        if owners.len() > s.cx.config.limits.size(&crate::fast::ROWS) {
            return Ok(None);
        }
        // Detach only the affected owners. Unchanged shards remain shared.
        let mut next = Partitions::new();
        if let Some(keys) = affected {
            next = resident_parts;
            for key in keys {
                if let Some(group) = next.edit(key).remove(&key) {
                    prev.insert(key, group);
                }
            }
        } else if cached {
            prev = resident_parts.into_groups();
        }
        if !sparse {
            reverse = Reverse::default();
            if epoch.is_some() {
                for (&key, group) in &prev {
                    reverse.update(key, &group.deps, true);
                }
            }
        }
        Ok(Some(Self {
            slot,
            domain,
            contract,
            recent,
            owners,
            prev,
            next,
            reverse,
            epoch,
            budget,
            closure_nodes: 0,
            sparse,
            changed: Default::default(),
            resident: cached,
        }))
    }
}
