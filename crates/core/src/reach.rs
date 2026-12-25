//! How far something goes from use to use.

use crate::users::Uses;
use aperture_model::*;
use aperture_module_api::Tests;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

/// Everything that uses `start`, directly or not: steps away and how likely
/// the whole chain is real.
pub fn users_of(u: &Uses, start: &[usize], depth: u32) -> BTreeMap<usize, (u32, f64)> {
    let mut dist: BTreeMap<usize, (u32, f64)> = start.iter().map(|i| (*i, (0, 1.0))).collect();
    let mut level = start.to_vec();
    for d in 1..=depth {
        let mut next = BTreeSet::new();
        for i in level {
            let p = dist[&i].1;
            for (j, sure) in u.of(i) {
                let q = p * sure;
                match dist.get_mut(&j) { None => { dist.insert(j, (d, q)); next.insert(j); } Some(x) if x.0 == d && x.1 < q => x.1 = q, _ => {} }
            }
        }
        level = next.into_iter().collect();
    }
    dist
}
pub const DEPTH: Limit = Limit::new("dependent_steps", 6, "Steps from use to use through which code counts as depending on a change, or as reached by a test.").within(1, 1_000);
/// For each symbol, how many others very likely depend on it.
pub fn dependents(u: &Uses, of: &[Option<usize>], depth: usize) -> Vec<usize> {
    of.par_iter().map_init(|| vec![0.0f64; u.graph.len()], |best, s| {
        let Some(s) = *s else { return 0 };
        best[s] = 1.0;
        let (mut seen, mut level) = (vec![s], vec![s]);
        for _ in 0..depth {
            let mut next = vec![];
            for i in level {
                let p = best[i];
                for (j, sure) in u.of(i) {
                    let q = p * sure;
                    if q >= 0.5 && best[j] == 0.0 { best[j] = q; seen.push(j); next.push(j); }
                }
            }
            level = next;
        }
        for i in &seen { best[*i] = 0.0; }
        seen.len() - 1
    }).collect()
}
/// Everything that tests use, directly or in a few steps.
pub fn tested(t: &Tests, u: &Uses, depth: usize) -> Vec<bool> {
    let g = &u.graph;
    let mut seen: Vec<bool> = g.nodes().map(|n| n.1).map(|n| matches!(n.kind, NodeKind::Symbol | NodeKind::File) && t.symbol(&n)).collect();
    let mut level: Vec<usize> = (0..seen.len()).filter(|i| seen[*i]).collect();
    for _ in 0..depth { if level.is_empty() { break; } let mut next = vec![]; for i in level { for (j, _) in u.by(i) { if !seen[j] { seen[j] = true; next.push(j); } } } level = next; }
    seen
}

