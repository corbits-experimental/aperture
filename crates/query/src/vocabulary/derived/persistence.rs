//! Persist the complete join, before projection. Replaying all bindings keeps
//! duplicate/conflict handling, projected values and proof generation live.
use super::join::{Observation, classify, observe};
use super::{Arc, Checked, Database, Listed, Mutex, Result, Setting, Supplier, Val, entities};
use crate::{
    plan::Set,
    vocabulary::checkpoint::{MAX_SHARD, decode, encode},
};
use aperture_model::{BlobId, NodeId};
use aperture_module_api::PredicateSlot;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

type Rows = Vec<(Vec<u32>, bool)>;
#[derive(Serialize, Deserialize)]
struct Group {
    observation: Observation,
    rows: Vec<(Vec<NodeId>, bool)>,
}
#[derive(Default, Serialize, Deserialize)]
struct Snapshot {
    revision: Option<BlobId>,
    groups: BTreeMap<NodeId, Group>,
}
struct Resident {
    contract: BlobId,
    epoch: u64,
    snapshot: Snapshot,
    reverse: BTreeSet<(NodeId, NodeId)>,
}
type Recent = Mutex<Option<Resident>>;

const SHARD: u8 = 65;
pub(super) fn bindings(
    s: &Setting,
    db: &mut Database,
    q: &Checked,
    inputs: &[Arc<dyn Supplier>],
    word: &str,
) -> Result<Option<Rows>> {
    if !s.materialize() || s.old {
        return Ok(None);
    }
    let Some(plan) = classify(q, inputs) else {
        return Ok(None);
    };
    let config = s.cx.config;
    let versions: Vec<_> =
        s.cx.analyses
            .iter()
            .map(|a| {
                let m = a.manifest();
                (m.id, m.version, m.predicates)
            })
            .collect();
    let contract = BlobId::of(
        format!(
            "yield-v1:{word}:{:?}:{:?}:{}:{versions:?}:{:?}:{:?}:{:?}:{:?}",
            q.plan, q.show, s.by_name, config.tests, config.facts, config.relations, config.limits
        )
        .as_bytes(),
    );
    let slot = PredicateSlot::Definition(contract.0[0] % 64);
    let budget = config.limits.share(2).min(MAX_SHARD);
    let most = config.limits.size(&crate::fast::ROWS);
    let files = s.cx.files;
    let connected = plan.iter().skip(1).all(|b| b.parent.is_some());
    let local = connected
        && plan.iter().flat_map(|b| &b.links).all(|(rel, _, _)| {
            *rel == "inside" || inputs.iter().any(|p| p.import_filter(rel).is_some())
        });
    let epoch = files.file_epoch(&s.graph);
    let revision = match &epoch {
        Some(e) => files.graph_revision(&s.graph, e.epoch, s.cx.progress)?,
        None => None,
    };
    let recent =
        s.cx.kept_by_content::<Recent>(&format!("yield-{}", contract.0[0] % 4))?;
    let cached = recent
        .lock()
        .unwrap()
        .take()
        .filter(|r| r.contract == contract);
    let reads = usize::from(cached.is_none());
    let prior = cached.as_ref().map(|r| r.epoch);
    let (mut snapshot, reverse) = match cached {
        Some(r) => (r.snapshot, r.reverse),
        None => (
            files
                .predicate_shards(slot, &[SHARD])?
                .pop()
                .flatten()
                .and_then(|d| (d.len() <= budget).then(|| decode(&d, contract)).flatten())
                .unwrap_or_default(),
            BTreeSet::new(),
        ),
    };
    let verified = revision.is_some() && revision == snapshot.revision;
    let mut dirty = vec![];
    let mut visited = 0;
    let same_epoch = prior.is_some() && prior == epoch.as_ref().map(|e| e.epoch);
    if !verified && !same_epoch {
        // After a verified reopen, even a formerly empty join has a complete
        // dependency set. Include changed IDs themselves to catch new owners.
        let changed = epoch
            .as_ref()
            .filter(|e| local && prior.and_then(|p| p.checked_add(1)) == Some(e.epoch))
            .and_then(|e| e.affected.as_deref())
            .filter(|ids| {
                !ids.iter()
                    .filter_map(|&id| s.graph.node(id))
                    .any(|n| files.semantics(n.lang()).shared)
            });
        let mut old = BTreeMap::new();
        let owners = if let Some(ids) = changed {
            let mut affected = ids.clone();
            for &id in ids {
                s.cx.progress.check()?;
                affected.extend(
                    reverse
                        .range((id, NodeId(0))..=(id, NodeId(u64::MAX)))
                        .map(|&(_, owner)| owner),
                );
            }
            for &id in &affected {
                if let Some(group) = snapshot.groups.remove(&id) {
                    old.insert(id, group);
                }
            }
            affected
                .into_iter()
                .filter(|&id| {
                    s.graph
                        .node(id)
                        .is_some_and(|n| entities::accepts(plan[0].kind, &n))
                })
                .collect()
        } else {
            old = std::mem::take(&mut snapshot.groups);
            entities::domain(s, plan[0].kind)
                .into_iter()
                .map(|x| s.graph.at(x as usize).id)
                .collect::<Vec<_>>()
        };
        let global = if connected {
            None
        } else {
            let Some(all) = observe(s, db, &plan, None, budget)? else {
                return Ok(None);
            };
            Some(all.fingerprint)
        };
        let mut cost = 0usize;
        for id in owners {
            s.cx.progress.check()?;
            visited += 1;
            let observation = match global {
                Some(fingerprint) => Observation {
                    fingerprint,
                    dependencies: BTreeSet::new(),
                    prefix_bound: 0,
                },
                None => {
                    let Some(group) = observe(s, db, &plan, Some(id), budget)? else {
                        return Ok(None);
                    };
                    group
                }
            };
            let mut group = Group {
                observation,
                rows: vec![],
            };
            cost += 160 + group.observation.dependencies.len() * 96;
            if cost > budget {
                return Ok(None);
            }
            if let Some(prev) = old.remove(&id)
                && prev.observation.fingerprint == group.observation.fingerprint
            {
                group.rows = prev.rows;
            } else {
                dirty.push(s.graph.idx(id).unwrap() as u32);
            }
            snapshot.groups.insert(id, group);
        }
    }
    if db.incomplete() {
        return Ok(None);
    }
    let owners = snapshot.groups.len();
    let misses = dirty.len();
    if misses > 0 {
        let mut p = q.plan.clone();
        if misses < owners {
            // The evaluator enforces query_rows at every join prefix. If a
            // merged prefix could overflow, run the original plan instead.
            if snapshot
                .groups
                .values()
                .fold(0usize, |n, g| n.saturating_add(g.observation.prefix_bound))
                > most
            {
                return Ok(None);
            }
            const CHANGED: &str = "yield:changed";
            db.add(Listed::new(CHANGED, &["owner"], move || {
                Ok(dirty.iter().map(|&i| (vec![Val::Id(i)], true)).collect())
            }));
            p.find[0].1 = Set::from(CHANGED, vec![], 0);
        }
        for (pos, (row, sure)) in crate::fast::complete(&p, db)?.rows.into_iter().enumerate() {
            if pos % 1024 == 0 {
                s.cx.progress.check()?;
            }
            let ids: Vec<_> = row.iter().map(|&x| s.graph.at(x as usize).id).collect();
            let Some(group) = snapshot.groups.get_mut(&ids[0]) else {
                return Ok(None);
            };
            group.rows.push((ids, sure));
        }
    }
    let mut rows = vec![];
    let mut size = 0usize;
    let mut reverse = BTreeSet::new();
    for (&owner, group) in &snapshot.groups {
        s.cx.progress.check()?;
        size += 160 + group.observation.dependencies.len() * 96;
        reverse.extend(group.observation.dependencies.iter().map(|&id| (id, owner)));
        for (ids, sure) in &group.rows {
            if rows.len() % 1024 == 0 {
                s.cx.progress.check()?;
            }
            if ids.len() != plan.len() || ids[0] != owner || rows.len() >= most {
                return Ok(None);
            }
            let Some(row) = ids
                .iter()
                .map(|&id| s.graph.idx(id).map(|i| i as u32))
                .collect::<Option<Vec<_>>>()
            else {
                return Ok(None);
            };
            rows.push((row, *sure));
            size += 48 + ids.len() * 8;
        }
    }
    rows.sort_unstable();
    s.cx.progress.check()?;
    snapshot.revision = revision;
    let mut writes = 0;
    if size <= budget {
        if !verified
            && !same_epoch
            && let Some(bytes) = encode(&snapshot, contract, budget)
        {
            s.cx.progress.check()?;
            files.publish_predicate(slot, vec![(SHARD, bytes)])?;
            writes = 1;
        }
        if let Some(e) = epoch
            && (!local
                || !s
                    .graph
                    .files()
                    .any(|(_, n)| files.semantics(n.lang()).shared))
        {
            *recent.lock().unwrap() = Some(Resident {
                contract,
                epoch: e.epoch,
                snapshot,
                reverse,
            });
        }
    }
    if s.cx.params.bool("explain") {
        let source = if verified && reads == 1 {
            ", verified restart"
        } else {
            ""
        };
        s.note(format!("derived.{word}: {} reused, {misses} recomputed, {writes} shards written, {reads} shards read, {visited} owners visited{source}",owners-misses));
    }
    Ok(Some(rows))
}
