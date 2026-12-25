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


/// Whatever leads anywhere, and how many of those that count it leads to, step
/// by step and itself included. Answers for all at once: one walk for each
/// would take hours where this takes a second.
pub fn reached(adj: &Adjacency, counts: &[bool], progress: &Progress) -> Result<Vec<u32>> {
    let comps = strongly_connected(adj);
    let mut of = vec![0u32; adj.len()];
    for (c, m) in comps.iter().enumerate() { for i in m { of[*i as usize] = c as u32; } }
    // Components come with everything they lead to before them.
    let next: Vec<Vec<u32>> = comps.par_iter().enumerate().map(|(c, m)| { let mut v: Vec<u32> = m.iter().flat_map(|i| &adj[*i as usize]).map(|j| of[*j as usize]).filter(|d| *d != c as u32).collect(); v.sort_unstable(); v.dedup(); v }).collect();
    // Only what counts gets a bit.
    let goals: Vec<(u32, u32)> = comps.iter().enumerate().map(|(c, m)| (c as u32, m.iter().filter(|i| counts[**i as usize]).count() as u32)).filter(|g| g.1 > 0).collect();
    // A block of goals at a time keeps memory small on large projects.
    const WORDS: usize = 4;
    let step = progress.step("what reaches what", goals.len().div_ceil(WORDS * 64));
    let sums = goals.par_chunks(WORDS * 64).map(|block| {
        let mut sum = vec![0u32; comps.len()];
        if !step.next() { return sum; }
        let first = block[0].0 as usize;
        let mut bits = vec![[0u64; WORDS]; comps.len() - first];
        let mut mine = block.iter().enumerate().peekable();
        for c in first..comps.len() {
            let mut b = [0u64; WORDS];
            // Those before the first goal lead to none of them.
            for d in &next[c] { if let Some(d) = (*d as usize).checked_sub(first) { for (x, y) in b.iter_mut().zip(&bits[d]) { *x |= y; } } }
            if let Some((k, _)) = mine.next_if(|g| g.1.0 as usize == c) { b[k / 64] |= 1 << (k % 64); }
            for (k, x) in b.iter().enumerate() { let mut x = *x; while x != 0 { sum[c] += block[k * 64 + x.trailing_zeros() as usize].1; x &= x - 1; } }
            bits[c - first] = b;
        }
        sum
    }).reduce(|| vec![0; comps.len()], |mut a, b| { for (x, y) in a.iter_mut().zip(b) { *x += y; } a });
    progress.check()?;
    Ok(of.iter().map(|c| sums[*c as usize]).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Against plain search, on graphs with cycles and more than one block.
    #[test]
    fn as_one_walk_for_each() {
        let mut x = 7u64;
        let mut next = |n: u64| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x % n };
        for (n, m) in [(1, 0), (40, 60), (60, 45), (2500, 2600), (2500, 5000)] {
            let mut adj: Adjacency = vec![vec![]; n];
            for _ in 0..m { let (a, b) = (next(n as u64) as usize, next(n as u64) as u32); if a != b as usize { adj[a].push(b); } }
            let counts: Vec<bool> = (0..n).map(|_| next(3) > 0).collect();
            let slow: Vec<u32> = (0..n).map(|s| { let mut seen = BTreeSet::from([s as u32]); let mut w = vec![s as u32]; while let Some(i) = w.pop() { for j in &adj[i as usize] { if seen.insert(*j) { w.push(*j); } } } seen.iter().filter(|i| counts[**i as usize]).count() as u32 }).collect();
            assert_eq!(reached(&adj, &counts, &Progress::default()).unwrap(), slow);
        }
    }
}
