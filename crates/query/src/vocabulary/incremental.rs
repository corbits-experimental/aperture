//! Exact direct dependencies, target-domain fingerprints for unconstrained
//! joins and component fingerprints for transitive predicates. Changed owners
//! enter the same evaluator as a cold query.
mod adjacency;
mod closure;
mod compare;
mod domain;
mod observations;
mod partitions;
mod reads;
mod refresh;
mod reverse;
mod snapshot;
mod storage;

use super::{IndexRows, Listed, RowIndex, Rows, Setting, Supplier, entities};
use crate::check::Checked;
use crate::plan::{Cond, Plan, Set, Source, Test};
use crate::relation::{Database, Relation, Take, Val};
use aperture_model::{
    BlobId, CodeGraph, Edge, EdgeKind, Error, NodeId, NodeKind, PredicateSchema, Progress, Result,
};
use aperture_module_api::{FactsView, FileEpoch, ImportFilter, PredicateSlot};
use partitions::Partitions;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};

use domain::Domain;
use reads::Reads;
pub(super) use reads::{graph_only, supported};
use reverse::Reverse;
fn store_for<'a>(s: &'a Setting) -> storage::Store<'a> {
    storage::Store {
        files: s.cx.files,
        progress: s.cx.progress,
        limit: s.cx.config.limits.share(2),
    }
}
fn digest(t: &impl Serialize) -> Result<BlobId> {
    let bytes = postcard::to_stdvec(t).map_err(|e| Error::invalid(e.to_string()))?;
    Ok(BlobId::of(&bytes))
}

// Local tests distinguish no value, possible evidence and definite matches.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct Dependencies {
    vertex: Option<BlobId>,
    component: Option<BlobId>,
    local: Vec<u8>,
    edges: Vec<Vec<(NodeId, bool)>>,
    targets: Vec<(NodeId, Vec<u8>)>,
}

#[derive(Clone, Serialize, Deserialize, Default)]
struct Group {
    deps: Dependencies,
    // Binary rows store stable endpoints. Scalars store the distinct count
    // (0/1 for Boolean properties) and whether any contribution is tentative.
    links: Vec<(NodeId, bool)>,
    count: usize,
    unknown: bool,
}
type Groups = BTreeMap<NodeId, Group>;

// Changing evaluator semantics requires a version bump even when the
// representation of a checked plan stays unchanged.
const EVALUATOR_VERSION: u32 = 8;
const SHARDS: u8 = 64;
use super::checkpoint::MAX_SHARD;
fn bucket(id: NodeId) -> u8 {
    id.0 as u8 % SHARDS
}
type Recent = Mutex<Option<Resident>>;
struct Resident {
    domain: Option<Domain>,
    epoch: Option<u64>,
    contract: BlobId,
    parts: Partitions,
    reverse: Reverse,
}
struct Update {
    revision: Option<BlobId>,
    verified: bool,
    shard_reads: usize,
    domain: Option<Domain>,
    contract: BlobId,
    slot: u8,
    recent: Arc<Recent>,
    epoch: Option<FileEpoch>,
    owners: Vec<u32>,
    closure_nodes: usize,
    sparse: bool,
    prev: Groups,
    next: Partitions,
    reverse: Reverse,
    changed: std::collections::BTreeSet<u8>,
    budget: usize,
    resident: bool,
}
pub(super) fn project(
    s: &Setting,
    q: &Checked,
    db: &mut Database,
    schema: &PredicateSchema,
    count: bool,
    inputs: &[Arc<dyn Supplier>],
) -> Result<Option<IndexRows>> {
    if !s.materialize() || s.old {
        return Ok(None);
    }
    let Some(reads) = Reads::compile(&q.plan, inputs) else {
        return Ok(None);
    };
    let Some(mut update) = Update::prepare(s, q, schema, count, &reads, inputs, db)? else {
        return Ok(None);
    };
    if update.sparse {
        reads.bind(s, db, inputs);
    }
    let Some(dirty) = update.compare(s, db, &reads)? else {
        return Ok(None);
    };
    let misses = dirty.len();
    update.evaluate(s, q, db, schema, count, dirty)?;
    update.finish(s, schema, misses).map(Some)
}
impl Update {
    fn evaluate(
        &mut self,
        s: &Setting,
        q: &Checked,
        db: &mut Database,
        schema: &PredicateSchema,
        count: bool,
        dirty: Vec<u32>,
    ) -> Result<()> {
        let g = &s.graph;
        let Self {
            next,
            sparse,
            owners,
            ..
        } = self;
        let misses = dirty.len();
        // All owners have the same distinct targets. Counting a full product
        // requires only the size of the right domain, even on a cold query.
        if count && q.plan.keep.is_none() {
            let targets = self.domain.as_ref().unwrap().len();
            for &i in &dirty {
                s.cx.progress.check()?;
                next.edit(g.at(i as usize).id)
                    .get_mut(&g.at(i as usize).id)
                    .unwrap()
                    .count = targets;
            }
        } else if misses != 0 {
            let mut plan = q.plan.clone();
            // This database is private to this invocation of the definition.
            if *sparse || misses < owners.len() {
                const CHANGED: &str = "derived:changed";
                db.add(Listed::new(CHANGED, &["owner"], move || {
                    Ok(dirty.iter().map(|&i| (vec![Val::Id(i)], true)).collect())
                }));
                plan.find[0].1 = Set::from(CHANGED, vec![], 0);
            }
            let mut matches = BTreeMap::<(NodeId, NodeId), bool>::new();
            for (ids, sure) in crate::fast::complete(&plan, db)?.rows {
                let id = |i: u32| g.at(i as usize).id;
                *matches
                    .entry((id(ids[0]), id(*ids.last().unwrap())))
                    .or_default() |= sure;
            }
            for ((a, b), sure) in matches {
                let group = next
                    .edit(a)
                    .get_mut(&a)
                    .ok_or_else(|| Error::invalid("derived row outside its domain"))?;
                group.count += 1;
                group.unknown |= !sure;
                if schema.value.is_none() {
                    group.links.push((b, sure));
                }
            }
        }
        Ok(())
    }
    fn finish(mut self, s: &Setting, schema: &PredicateSchema, misses: usize) -> Result<IndexRows> {
        let most = s.cx.config.limits.size(&crate::fast::ROWS);
        let Self {
            ref mut reverse,
            ref mut next,
            ref prev,
            ref mut changed,
            sparse,
            ..
        } = self;
        for (&id, group) in prev {
            s.cx.progress.check()?;
            reverse.update(id, &group.deps, false);
        }
        changed.extend(prev.keys().map(|&id| bucket(id)));
        for n in 0..SHARDS {
            if !sparse || changed.contains(&n) {
                next.summarize(n);
            }
        }
        let owner_count = next.len();
        if next.matched() > most || owner_count > most {
            return Err(Error::invalid(format!(
                "more than {most} derived rows; check query_rows"
            )));
        }
        let index_bytes = self.domain.as_ref().map_or(0, Domain::bytes) + reverse.bytes();
        let checkpoint = self
            .revision
            .filter(|_| !self.verified)
            .map(|r| (r, index_bytes, (&self.domain, &*reverse)));
        let written = storage::publish(
            store_for(s),
            self.slot,
            self.contract,
            next,
            changed,
            checkpoint,
        )?;
        let Self {
            next,
            owners,
            domain,
            epoch,
            reverse,
            contract,
            recent,
            prev,
            ..
        } = self;
        if next.bytes() + index_bytes <= s.cx.config.limits.share(2) {
            *recent.lock().unwrap() = Some(Resident {
                domain,
                contract,
                epoch: epoch.map(|e| e.epoch),
                parts: next.clone(),
                reverse,
            });
        }
        if s.cx.params.bool("explain") {
            let shards = if written == 1 { "shard" } else { "shards" };
            let reads = self.shard_reads;
            let source = if self.verified {
                ", verified restart"
            } else {
                ""
            };
            let checked = owners.len();
            s.note(format!("{}: {} reused, {misses} recomputed, {} removed owners, {checked} checked, {written} {shards} written, {reads} shards read, {checked} owners visited, {} closure nodes{source}",schema.name,owner_count-misses,prev.len(),self.closure_nodes));
        }
        Ok(next.index(schema.value.is_some()))
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    struct Truncated;
    impl Relation for Truncated {
        fn name(&self) -> &str {
            "truncated"
        }
        fn columns(&self) -> &[&'static str] {
            &["owner"]
        }
        fn cost(&self, _: &[bool]) -> Option<f64> {
            Some(1.)
        }
        fn rows(&self, _: &[Option<Val>], _: &[bool], _: Take) -> Result<()> {
            Ok(())
        }
        fn gave_up(&self) -> bool {
            true
        }
    }
    #[test]
    fn incomplete_search_cannot_establish_zero() {
        let mut db = Database::default();
        db.add(Truncated);
        let p = Plan::find(Set::from("truncated", vec![], 0));
        assert!(crate::fast::complete(&p, &db).is_err());
    }
    #[test]
    fn damaged_or_incompatible_shards_miss() {
        let version = BlobId::of(b"version one");
        let mut b = vec![0; 20];
        b.extend_from_slice(&version.0);
        b.extend(postcard::to_stdvec(&Groups::new()).unwrap());
        let checksum = BlobId::of(&b[20..]);
        b[..20].copy_from_slice(&checksum.0);
        assert!(storage::load(&b, version).is_some());
        assert!(storage::load(&b, BlobId::of(b"version two")).is_none());
        b[40] ^= 1;
        assert!(storage::load(&b, version).is_none());
        assert!(storage::load(&b[..30], version).is_none());
    }
}
