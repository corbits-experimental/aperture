//! Classify supported join plans and observe stable dependency keys.
use super::{Arc, Checked, Database, Result, Setting, Supplier, Val, entities};
use crate::{
    check::Col,
    plan::{Cond, Set, Source, Test},
};
use aperture_model::{BlobId, NodeId};
use std::collections::BTreeSet;
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Observation {
    pub(super) fingerprint: BlobId,
    // Include candidates that failed a filter or didn't extend to a row.
    pub(super) dependencies: BTreeSet<NodeId>,
    pub(super) prefix_bound: usize,
}
// The first mandatory edge from an earlier binding bounds the candidate
// domain. Other edges (including negated ones) are observations only.
pub(super) struct Binding<'a> {
    pub(super) kind: &'a str,
    properties: Vec<&'a Source>,
    pub(super) links: Vec<(&'a str, bool, usize)>,
    pub(super) parent: Option<(usize, usize)>,
}

pub(super) fn classify<'a>(
    q: &'a Checked,
    inputs: &[Arc<dyn Supplier>],
) -> Option<Vec<Binding<'a>>> {
    let p = &q.plan;
    if !p.define.is_empty() || !q.named.is_empty() || p.find.is_empty() {
        return None;
    }
    let mut bindings = Vec::new();
    for (_, set) in &p.find {
        let Set::From {
            rel,
            tests,
            take: 0,
        } = set
        else {
            return None;
        };
        let [(1, Test::Is(Val::Text(kind)))] = tests.as_slice() else {
            return None;
        };
        if rel != "things" || !matches!(kind.as_ref(), "file" | "function" | "type") {
            return None;
        }
        bindings.push(Binding {
            kind,
            properties: vec![],
            links: vec![],
            parent: None,
        });
    }
    let index = |name: &str| p.find.iter().position(|(n, _)| n == name);
    let property = |i: usize, sources: &'a [Source], bindings: &mut Vec<Binding<'a>>| {
        for src in sources {
            if src.rel != "things" || src.key != 0 || src.col == 0 || !src.with.is_empty() {
                return None;
            }
            bindings.get_mut(i)?.properties.push(src);
        }
        Some(())
    };
    for (_, col) in &q.show {
        match col {
            Col::Thing(_) => (),
            Col::Prop { of, via, from, .. } if via.is_empty() => {
                property(*of, from, &mut bindings)?
            }
            _ => return None,
        }
    }
    let mut pending: Vec<_> = p.keep.iter().map(|c| (c, true)).collect();
    while let Some((c, required)) = pending.pop() {
        match c {
            Cond::And(cs) => pending.extend(cs.iter().map(|c| (c, required))),
            Cond::Or(cs) => pending.extend(cs.iter().map(|c| (c, false))),
            Cond::Not(c) => pending.push((c, false)),
            Cond::Test { var, from, .. } => property(index(var)?, from, &mut bindings)?,
            Cond::Compare((a, x), _, (b, y), _) => {
                property(index(a)?, x, &mut bindings)?;
                property(index(b)?, y, &mut bindings)?;
            }
            Cond::In(_, s) if matches!(**s, Set::Var(_)) => (),
            Cond::Link { var, rel, back, to }
                if rel == "inside"
                    || inputs
                        .iter()
                        .any(|p| p.graph_local(rel) && p.reproducible(rel)) =>
            {
                let Set::Var(other) = &**to else { return None };
                let (a, b) = (index(var)?, index(other)?);
                let (i, j) = (a.min(b), a.max(b));
                let edge = bindings[i].links.len();
                bindings[i].links.push((rel, *back ^ (a > b), j));
                if required && i != j && bindings[j].parent.is_none() {
                    bindings[j].parent = Some((i, edge));
                }
            }
            _ => return None,
        }
    }
    Some(bindings)
}

// Observe each reachable candidate once per binding, not once per join
// tuple. Stable ordering makes a dense graph renumbering invisible.
pub(super) fn observe(
    s: &Setting,
    db: &Database,
    bindings: &[Binding],
    owner: Option<NodeId>,
    budget: usize,
) -> Result<Option<Observation>> {
    let mut candidates = vec![BTreeSet::new(); bindings.len()];
    let mut dependencies = BTreeSet::new();
    let mut bytes = Vec::new();
    let mut prefix_bound = 1usize;
    for (i, b) in bindings.iter().enumerate() {
        if let Some(id) = owner {
            if i == 0 {
                candidates[i].insert(id);
            }
        } else {
            candidates[i].extend(
                entities::domain(s, b.kind)
                    .into_iter()
                    .map(|x| s.graph.at(x as usize).id),
            );
        }
        let domain = std::mem::take(&mut candidates[i]);
        if domain.len() > budget / 40 {
            return Ok(None);
        }
        if i + 1 < bindings.len() {
            prefix_bound = prefix_bound.saturating_mul(domain.len().max(1));
        }
        bytes.extend_from_slice(&domain.len().to_le_bytes());
        for id in domain {
            s.cx.progress.check()?;
            if bytes.len() > budget || dependencies.len() > budget / 40 {
                return Ok(None);
            }
            dependencies.insert(id);
            bytes.extend_from_slice(&id.0.to_le_bytes());
            let x = s.graph.idx(id).unwrap() as u32;
            for src in &b.properties {
                let vals = crate::fast::values(db, std::slice::from_ref(src), x)?;
                let data = format!("{vals:?}");
                bytes.extend_from_slice(&data.len().to_le_bytes());
                bytes.extend_from_slice(data.as_bytes());
            }
            for (k, &(rel, back, j)) in b.links.iter().enumerate() {
                let mut edges = BTreeSet::new();
                db.link(rel, back)?.of(x, &mut |y, sure| {
                    if let Some(n) = s.node(y)
                        && entities::accepts(bindings[j].kind, &n)
                    {
                        edges.insert((n.id, sure));
                    }
                })?;
                bytes.extend_from_slice(&edges.len().to_le_bytes());
                for (target, sure) in edges {
                    bytes.extend_from_slice(&target.0.to_le_bytes());
                    bytes.push(sure as u8);
                    if owner.is_some() && bindings[j].parent == Some((i, k)) {
                        candidates[j].insert(target);
                    }
                }
            }
        }
    }
    Ok(Some(Observation {
        fingerprint: BlobId::of(&bytes),
        dependencies,
        prefix_bound,
    }))
}
