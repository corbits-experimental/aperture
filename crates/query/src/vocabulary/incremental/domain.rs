//! Compare target domains and value buckets for global joins.
use super::observations::{ScalarKey, scalar};
use super::{
    BTreeMap, BlobId, Database, NodeId, OnceLock, Result, Setting, Source, digest, entities,
    observations::local, reads::Reads,
};
use super::{Deserialize, Serialize};
// A key identifies one equality class. None is the wildcard for unknown
// values, which can join any class. A Cartesian join has one wildcard class.
type Key = Option<BlobId>;
fn keys(db: &Database, i: u32, src: Option<&Source>) -> Result<Vec<Key>> {
    let Some(src) = src else {
        return Ok(vec![None]);
    };
    scalar(db, i, src)?
        .into_iter()
        .map(|(v, _)| match v {
            ScalarKey::Unknown => Ok(None),
            _ => digest(&v).map(Some),
        })
        .collect()
}
#[derive(Default, Serialize, Deserialize)]
struct Bucket {
    targets: BTreeMap<NodeId, BlobId>,
    owners: std::collections::BTreeSet<NodeId>,
    #[serde(skip)]
    fingerprint: OnceLock<BlobId>,
}
impl Bucket {
    fn signature(&self) -> Result<Option<BlobId>> {
        if self.targets.is_empty() {
            return Ok(None);
        }
        if let Some(id) = self.fingerprint.get() {
            return Ok(Some(*id));
        }
        let id = digest(&self.targets)?;
        Ok(Some(*self.fingerprint.get_or_init(|| id)))
    }
}
#[derive(PartialEq, Serialize, Deserialize)]
struct Entry {
    owners: Vec<Key>,
    targets: Vec<Key>,
    value: Option<BlobId>,
}
impl Entry {
    // Keep both memberships. For example a file and a function can join
    // on path; a change to either side updates the corresponding bucket.
    fn read(s: &Setting, db: &Database, i: usize, reads: &Reads) -> Result<Option<Self>> {
        let node = s.graph.at(i);
        let owner = entities::accepts(reads.owner, &node);
        let target = entities::accepts(reads.target.unwrap(), &node);
        if !owner && !target {
            return Ok(None);
        }
        let i = i as u32;
        Ok(Some(Self {
            owners: if owner {
                keys(db, i, reads.equality.map(|x| x.0))?
            } else {
                vec![]
            },
            targets: if target {
                keys(db, i, reads.equality.map(|x| x.1))?
            } else {
                vec![]
            },
            value: if target {
                Some(digest(&local(db, i, &reads.local[1])?)?)
            } else {
                None
            },
        }))
    }
}
#[derive(Default, Serialize, Deserialize)]
pub(super) struct Domain {
    entries: BTreeMap<NodeId, Entry>,
    target_count: usize,
    buckets: BTreeMap<Key, Bucket>,
    #[serde(skip)]
    all: OnceLock<BlobId>,
}
impl Domain {
    pub(super) fn bytes(&self) -> usize {
        self.entries.len() * 384 + self.buckets.len() * 192
    }
    pub(super) fn len(&self) -> usize {
        self.target_count
    }
    fn insert(&mut self, id: NodeId, entry: Entry) {
        self.target_count += usize::from(entry.value.is_some());
        for &k in &entry.owners {
            self.buckets.entry(k).or_default().owners.insert(id);
        }
        for &k in &entry.targets {
            let group = self.buckets.entry(k).or_default();
            group.targets.insert(id, entry.value.unwrap());
            group.fingerprint.take();
        }
        self.entries.insert(id, entry);
        self.all.take();
    }
    pub(super) fn build(
        s: &Setting,
        db: &Database,
        reads: &Reads,
        budget: &mut usize,
    ) -> Result<Option<Self>> {
        let mut index = Self::default();
        for (i, node) in s.graph.nodes() {
            s.cx.progress.check()?;
            let Some(entry) = Entry::read(s, db, i, reads)? else {
                continue;
            };
            let Some(left) = budget.checked_sub(768 + reads.local[1].len() * 32) else {
                return Ok(None);
            };
            *budget = left;
            index.insert(node.id, entry);
        }
        Ok(Some(index))
    }
    // Revisit owners of the old and new keys, including unknowns.
    pub(super) fn patch(
        &mut self,
        s: &Setting,
        db: &Database,
        reads: &Reads,
        changed: &mut std::collections::BTreeSet<NodeId>,
    ) -> Result<()> {
        let mut affected = std::collections::BTreeSet::new();
        for &id in changed.iter() {
            s.cx.progress.check()?;
            let new = s
                .graph
                .idx(id)
                .map(|i| Entry::read(s, db, i, reads))
                .transpose()?
                .flatten();
            if self.entries.get(&id) == new.as_ref() {
                continue;
            }
            if let Some(old) = self.entries.remove(&id) {
                self.target_count -= usize::from(old.value.is_some());
                for &k in &old.owners {
                    self.buckets.get_mut(&k).unwrap().owners.remove(&id);
                }
                for &k in &old.targets {
                    let b = self.buckets.get_mut(&k).unwrap();
                    b.targets.remove(&id);
                    b.fingerprint.take();
                    affected.insert(k);
                }
                for k in old.owners.iter().chain(&old.targets) {
                    if self
                        .buckets
                        .get(k)
                        .is_some_and(|b| b.targets.is_empty() && b.owners.is_empty())
                    {
                        self.buckets.remove(k);
                    }
                }
                self.all.take();
            }
            if let Some(e) = new {
                affected.extend(e.targets.iter().copied());
                self.insert(id, e);
            }
        }
        if affected.contains(&None) {
            changed.extend(self.entries.keys().copied());
        } else if !affected.is_empty() {
            affected.insert(None);
            for key in affected {
                if let Some(b) = self.buckets.get(&key) {
                    changed.extend(&b.owners);
                }
            }
        }
        Ok(())
    }
    pub(super) fn for_owner(&self, db: &Database, i: u32, reads: &Reads) -> Result<BlobId> {
        let owner = keys(db, i, reads.equality.map(|x| x.0))?;
        let signature = |k: &Key| self.buckets.get(k).map_or(Ok(None), Bucket::signature);
        if owner.contains(&None) {
            if let Some(id) = self.all.get() {
                return Ok(*id);
            }
            let mut all = vec![];
            for (k, b) in &self.buckets {
                if let Some(id) = b.signature()? {
                    all.push((k, id));
                }
            }
            let result = digest(&all)?;
            return Ok(*self.all.get_or_init(|| result));
        }
        let mut buckets = vec![signature(&None)?];
        for k in owner {
            buckets.push(signature(&k)?);
        }
        digest(&buckets)
    }
}
