//! Fingerprint affected components using unchanged successors as boundaries.
use super::{
    BlobId, Database, FxHashMap, Groups, NodeId, Result, Setting, digest, observations::local,
    partitions::Partitions, reads::Reads,
};
use aperture_model::strongly_connected;
// With no producer delta we must compare each immediate neighborhood. A
// coherent resident result still lets us skip SCC computation outside the
// reverse closure of the changed vertices. Never combine unrelated disk
// shards as a previous graph.
fn affected(adj: &[Vec<u32>], nodes: &[(NodeId, BlobId)], previous: &Groups) -> Vec<bool> {
    let mut changed = vec![false; adj.len()];
    let mut pending = vec![];
    let mut incoming = vec![vec![]; adj.len()];
    for (i, (id, stamp)) in nodes.iter().enumerate() {
        if previous.get(id).and_then(|g| g.deps.vertex) != Some(*stamp) {
            changed[i] = true;
            pending.push(i);
        }
        for &j in &adj[i] {
            incoming[j as usize].push(i);
        }
    }
    while let Some(i) = pending.pop() {
        for &j in &incoming[i] {
            if !changed[j] {
                changed[j] = true;
                pending.push(j);
            }
        }
    }
    changed
}
pub(super) struct Signatures {
    pub(super) vertices: Vec<BlobId>,
    pub(super) keys: Vec<BlobId>,
    pub(super) neighbors: Vec<Vec<(NodeId, bool)>>,
    pub(super) visited: usize,
}
/// Hash the condensation DAG from sinks to sources. Each component depends
/// on its members, precise edge certainty, target tests, and all descendants.
/// A cycle has one signature; no reachability matrix is constructed.
pub(super) fn closure(
    s: &Setting,
    db: &Database,
    owners: &[u32],
    reads: &Reads,
    boundary: &Partitions,
    previous: Option<&Groups>,
    budget: &mut usize,
) -> Result<Option<Signatures>> {
    let n = owners.len();
    let Some(left) = budget.checked_sub(n.saturating_mul(240)) else {
        return Ok(None);
    };
    *budget = left;
    let mut external = vec![vec![]; n];
    let mut neighbors = vec![vec![]; n];
    let mut adj = vec![vec![]; n];
    let mut nodes = Vec::with_capacity(n);
    let index: FxHashMap<_, _> = owners
        .iter()
        .enumerate()
        .map(|(pos, &id)| (id, pos as u32))
        .collect();
    let links = reads
        .reach
        .iter()
        .map(|(rel, back)| db.link(rel, *back))
        .collect::<Result<Vec<_>>>()?;
    for (pos, &i) in owners.iter().enumerate() {
        s.cx.progress.check()?;
        let id = s.graph.at(i as usize).id;
        let mut edges = vec![];
        let mut supported = true;
        for (k, link) in links.iter().enumerate() {
            link.of(i, &mut |j, sure| {
                if !supported {
                    return;
                }
                let Some(left) = budget.checked_sub(64) else {
                    supported = false;
                    return;
                };
                *budget = left;
                let dest = s.graph.at(j as usize).id;
                if let Some(&target) = index.get(&j) {
                    adj[pos].push(target);
                } else if let Some(key) = boundary.get(dest).and_then(|group| group.deps.component)
                {
                    external[pos].push((dest, key));
                } else {
                    supported = false;
                    return;
                }
                neighbors[pos].push((dest, sure));
                edges.push((k, dest, sure));
            })?;
            if !supported {
                return Ok(None);
            }
        }
        edges.sort_unstable();
        nodes.push((id, digest(&(edges, local(db, i, &reads.local[1])?))?));
    }
    let mut out = vec![None; n];
    let mut subset = vec![];
    let mut remap = vec![];
    if let Some(previous) = previous {
        let Some(left) =
            budget.checked_sub(n * 48 + adj.iter().map(|v| v.len() * 16).sum::<usize>())
        else {
            return Ok(None);
        };
        *budget = left;
        let changed = affected(&adj, &nodes, previous);
        let mut index = vec![0; n];
        for (i, &dirty) in changed.iter().enumerate() {
            if dirty {
                index[i] = remap.len() as u32;
                remap.push(i as u32);
            } else {
                out[i] = previous[&nodes[i].0].deps.component;
            }
        }
        for &i in &remap {
            subset.push(
                adj[i as usize]
                    .iter()
                    .filter_map(|&j| changed[j as usize].then_some(index[j as usize]))
                    .collect(),
            );
        }
    }
    let visited = if previous.is_some() { remap.len() } else { n };
    for mut component in strongly_connected(if previous.is_some() { &subset } else { &adj }) {
        if previous.is_some() {
            for i in &mut component {
                *i = remap[*i as usize];
            }
        }
        s.cx.progress.check()?;
        let mut members = vec![];
        let mut downstream = vec![];
        for &i in &component {
            members.push(nodes[i as usize]);
            downstream.append(&mut external[i as usize]);
            for &j in &adj[i as usize] {
                if let Some(key) = out[j as usize] {
                    downstream.push((nodes[j as usize].0, key));
                }
            }
        }
        members.sort_unstable();
        downstream.sort_unstable();
        let key = digest(&(members, downstream))?;
        for i in component {
            out[i as usize] = Some(key);
        }
    }
    Ok(Some(Signatures {
        vertices: nodes.into_iter().map(|x| x.1).collect(),
        keys: out.into_iter().map(Option::unwrap).collect(),
        neighbors,
        visited,
    }))
}
