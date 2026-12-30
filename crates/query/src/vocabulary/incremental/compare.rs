//! Compare owner dependencies and collect dirty identities for the unchanged planner.
use super::{
    Database, Dependencies, Error, FxHashMap, Group, Result, Setting, Update, bucket,
    closure::closure, domain::Domain, entities, observations::local, reads::Reads,
};
impl Update {
    pub(super) fn compare(
        &mut self,
        s: &Setting,
        db: &Database,
        reads: &Reads,
    ) -> Result<Option<Vec<u32>>> {
        let g = &s.graph;
        let most = db.limits.size(&crate::fast::ROWS);
        let Self {
            owners,
            prev,
            next,
            reverse,
            epoch,
            changed,
            budget,
            ..
        } = self;
        if reads.global && self.domain.is_none() {
            self.domain = Domain::build(s, db, reads, budget)?;
            if self.domain.is_none() {
                return Ok(None);
            }
        }
        let domain = &self.domain;
        let mut signatures = if owners.is_empty() || reads.reach.is_empty() {
            None
        } else {
            let Some(keys) = closure(
                s,
                db,
                owners,
                reads,
                next,
                (self.resident && !self.sparse).then_some(&*prev),
                budget,
            )?
            else {
                return Ok(None);
            };
            self.closure_nodes = keys.visited;
            Some(keys)
        };

        let mut dirty = Vec::new();
        let mut targets = FxHashMap::default();
        let mut links = None;

        let mut total = 0usize;
        for (pos, &i) in owners.iter().enumerate() {
            s.cx.progress.check()?;
            let key = g.at(i as usize).id;
            let old = prev.remove(&key);

            let Some(left) =
                budget.checked_sub(256 + reads.local[0].len() * 20 + reads.edges.len() * 32)
            else {
                return Ok(None);
            };
            *budget = left;
            if links.is_none() {
                links = Some(
                    reads
                        .edges
                        .iter()
                        .map(|(rel, back)| db.link(rel, *back))
                        .collect::<Result<Vec<_>>>()?,
                );
            }
            let mut deps = Dependencies {
                local: local(db, i, &reads.local[0])?,
                ..Default::default()
            };
            if let Some(signatures) = &mut signatures {
                deps.vertex = Some(signatures.vertices[pos]);
                deps.component = Some(signatures.keys[pos]);
                let mut adjacent = std::mem::take(&mut signatures.neighbors[pos]);
                adjacent.sort_unstable();
                deps.edges.push(adjacent);
            }
            if let Some(domain) = domain {
                deps.local
                    .extend_from_slice(&domain.for_owner(db, i, reads)?.0);
            }
            for link in links.as_deref().unwrap_or_default() {
                let mut edges = vec![];
                let cost = 96 + reads.local[1].len() * 20;
                let max = (*budget / cost).min(most - total);
                let mut over = false;
                link.of(i, &mut |j, sure| {
                    if let Some(n) = s.node(j)
                        && entities::accepts(reads.target.unwrap(), &n)
                    {
                        if edges.len() < max {
                            edges.push((n.id, sure))
                        } else {
                            over = true
                        }
                    }
                })?;
                if over {
                    return Ok(None);
                }
                total += edges.len();
                *budget -= edges.len() * cost;
                edges.sort_unstable();
                if !reads.local[1].is_empty() {
                    for &(id, _) in &edges {
                        s.cx.progress.check()?;
                        let entry = match targets.entry(id) {
                            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                            std::collections::hash_map::Entry::Vacant(e) => {
                                e.insert(local(db, g.idx(id).unwrap() as u32, &reads.local[1])?)
                            }
                        };
                        deps.targets.push((id, entry.clone()));
                    }
                }
                deps.edges.push(edges);
            }
            if epoch.is_some() && old.as_ref().is_none_or(|g| g.deps.edges != deps.edges) {
                if let Some(group) = &old {
                    reverse.update(key, &group.deps, false);
                }
                reverse.update(key, &deps, true);
            }
            if let Some(group) = old.filter(|old| old.deps == deps) {
                next.edit(key).insert(key, group);
            } else {
                changed.insert(bucket(key));
                dirty.push(i);
                next.edit(key).insert(
                    key,
                    Group {
                        deps,
                        ..Default::default()
                    },
                );
            }
        }
        if db.incomplete() {
            return Err(Error::invalid("incomplete inputs for derived predicate"));
        }
        Ok(Some(dirty))
    }
}
