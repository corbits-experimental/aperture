//! Stable owner partitions. Only shards touched by a delta need to be
//! copied when another query still reads the preceding snapshot.
use super::{Arc, BlobId, Group, Groups, NodeId, SHARDS, bucket};
#[derive(Clone, Default)]
pub(super) struct Partitions {
    parts: Vec<Arc<Groups>>,
    pub(super) hashes: Vec<Option<BlobId>>,
    stats: Vec<(usize, usize)>,
}
impl Partitions {
    pub(super) fn new() -> Self {
        Self {
            parts: (0..SHARDS).map(|_| Arc::new(Groups::new())).collect(),
            hashes: vec![None; SHARDS as usize],
            stats: vec![(0, 0); SHARDS as usize],
        }
    }
    pub(super) fn restore(&mut self, n: u8, groups: Groups) {
        self.parts[n as usize] = Arc::new(groups);
        self.summarize(n);
    }
    pub(super) fn into_groups(self) -> Groups {
        self.parts
            .into_iter()
            .flat_map(Arc::unwrap_or_clone)
            .collect()
    }
    pub(super) fn get(&self, id: NodeId) -> Option<&Group> {
        self.part(bucket(id)).get(&id)
    }
    pub(super) fn part(&self, n: u8) -> &Groups {
        &self.parts[n as usize]
    }
    pub(super) fn edit(&mut self, id: NodeId) -> &mut Groups {
        Arc::make_mut(&mut self.parts[bucket(id) as usize])
    }
    pub(super) fn len(&self) -> usize {
        self.parts.iter().map(|p| p.len()).sum()
    }
    pub(super) fn iter(&self) -> impl Iterator<Item = (&NodeId, &Group)> {
        self.parts.iter().flat_map(|p| p.iter())
    }
    pub(super) fn summarize(&mut self, n: u8) {
        let mut bytes = 0;
        let mut matched = 0;
        for group in self.part(n).values() {
            matched += group.count;
            bytes += 256
                + group.links.len() * 16
                + group.deps.local.len()
                + group
                    .deps
                    .edges
                    .iter()
                    .map(|e| 32 + 16 * e.len())
                    .sum::<usize>()
                + group
                    .deps
                    .targets
                    .iter()
                    .map(|t| 48 + t.1.len())
                    .sum::<usize>();
        }
        self.stats[n as usize] = (matched, bytes);
    }
    pub(super) fn matched(&self) -> usize {
        self.stats.iter().map(|x| x.0).sum()
    }
    pub(super) fn bytes(&self) -> usize {
        self.stats.iter().map(|x| x.1).sum()
    }
}
