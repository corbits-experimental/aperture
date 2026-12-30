//! Select the invalidation frontier using the preceding verified snapshot.
use super::{
    Arc, BlobId, Checked, Database, Domain, EVALUATOR_VERSION, Groups, PredicateSchema, Recent,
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
            format!(
                "local-{EVALUATOR_VERSION}:{schema:?}:{count}:{:?}:{}",
                q.plan, s.by_name
            )
            .as_bytes(),
        );
        let slot = contract.0[0] % 64;
        let store = s.cx.files;
        let g = &s.graph;
        let mut epoch = if reads.import_local(inputs) {
            store.file_epoch(g)
        } else {
            None
        };
        let mut revision = match &epoch {
            Some(e) => store.graph_revision(g, e.epoch, s.cx.progress)?,
            None => None,
        };
        // Aliases can retain the same checked plan across producer changes.
        if let Some(graph) = revision {
            let versions: Vec<_> =
                s.cx.analyses
                    .iter()
                    .flat_map(|a| {
                        let m = a.manifest();
                        m.predicates
                            .into_iter()
                            .map(move |p| (m.id.clone(), m.version, p.name, p.version))
                    })
                    .collect();
            let config = s.cx.config;
            revision = Some(super::digest(&(
                graph,
                versions,
                format!(
                    "{:?}:{:?}:{:?}",
                    config.tests, config.facts, config.relations
                ),
            ))?);
        }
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
        let mut verified = false;
        let mut shard_reads = 0;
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
            let Some((parts, indexes)) = super::storage::restore::<(Option<Domain>, Reverse)>(
                store_for(s),
                slot,
                contract,
                revision,
                &mut budget,
                &mut shard_reads,
            )?
            else {
                return Ok(None);
            };
            verified = indexes.is_some();
            let (domain, reverse) = indexes.unwrap_or_default();
            Resident {
                epoch: epoch.as_ref().filter(|_| verified).map(|e| e.epoch),
                domain,
                contract,
                parts,
                reverse,
            }
        };
        // A complete resident snapshot can be patched by stable ID. When the
        // graph missed a revision or the cache is incomplete, validate all owners.
        let mut affected = match (&epoch, prior) {
            (Some(current), Some(last)) if current.epoch == last => Some(Default::default()),
            (Some(current), Some(last)) if last.checked_add(1) == Some(current.epoch) => current
                .affected
                .as_deref()
                .map(|changed| reverse.affected(changed, !reads.reach.is_empty(), s.cx.progress))
                .transpose()?,
            _ => None,
        };
        if let Some(keys) = &mut affected
            && let Some(index) = domain.as_mut()
        {
            index.patch(s, db, reads, keys)?;
        }
        let imports = reads.uses_imports();
        let shared = |i: u32| imports && store.semantics(g.at(i as usize).lang()).shared;
        let mut owners = Vec::new();
        if let Some(keys) = &affected {
            owners.extend(
                keys.iter()
                    .filter_map(|&key| g.idx(key))
                    .filter(|&i| entities::accepts(&schema.key[0], &g.at(i)))
                    .map(|i| i as u32),
            );
            if keys
                .iter()
                .filter_map(|&id| g.idx(id))
                .any(|i| shared(i as u32))
            {
                affected = None;
            }
        }
        let sparse = affected.is_some();
        if !sparse {
            domain = None;
            owners = entities::domain(s, &schema.key[0]);
            if epoch.is_some() && imports && g.files().any(|(i, _)| shared(i as u32)) {
                epoch = None;
                revision = None;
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
                s.cx.progress.check()?;
                if next.get(key).is_some()
                    && let Some(group) = next.edit(key).remove(&key)
                {
                    prev.insert(key, group);
                }
            }
        } else {
            next.hashes.clone_from(&resident_parts.hashes);
            prev = resident_parts.into_groups();
        }
        if !sparse {
            reverse = Reverse::default();
            if epoch.is_some() {
                for (&key, group) in &prev {
                    s.cx.progress.check()?;
                    reverse.update(key, &group.deps, true);
                }
            }
        }
        Ok(Some(Self {
            slot,
            revision,
            verified,
            shard_reads,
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
