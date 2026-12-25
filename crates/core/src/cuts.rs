//! What to cut so that a circle ends. Everything here takes one strongly
//! connected graph, without an edge from a node to itself.

use aperture_model::{Adjacency, strongly_connected};
use rayon::prelude::*;

/// The nearest node that every way from `root` to each node passes, by
/// Cooper, Harvey and Kennedy.
fn dominators(adj: &Adjacency, back: &Adjacency, root: u32) -> Vec<u32> {
    let n = adj.len();
    let (mut order, mut seen) = (vec![], vec![false; n]);
    let mut work = vec![(root, 0)];
    seen[root as usize] = true;
    while let Some((x, k)) = work.pop() {
        let Some(y) = adj[x as usize].get(k).copied() else { order.push(x); continue };
        work.push((x, k + 1));
        if !std::mem::replace(&mut seen[y as usize], true) { work.push((y, 0)); }
    }
    let mut at = vec![0; n];
    for (i, x) in order.iter().enumerate() { at[*x as usize] = i; }
    let mut up = vec![u32::MAX; n];
    up[root as usize] = root;
    let mut more = true;
    while std::mem::take(&mut more) {
        for x in order.iter().rev().filter(|x| **x != root) {
            let meet = |mut a: u32, mut b: u32| { while a != b { while at[a as usize] < at[b as usize] { a = up[a as usize]; } while at[b as usize] < at[a as usize] { b = up[b as usize]; } } a };
            let Some(new) = back[*x as usize].iter().copied().filter(|p| up[*p as usize] != u32::MAX).reduce(meet) else { continue };
            if up[*x as usize] != new { up[*x as usize] = new; more = true; }
        }
    }
    up
}
fn turned(adj: &Adjacency) -> Adjacency {
    let mut b = vec![vec![]; adj.len()];
    for (i, v) in adj.iter().enumerate() { for j in v { b[*j as usize].push(i as u32); } }
    b
}
/// Edges that every way from the root to somewhere takes.
fn bridges(adj: &Adjacency, back: &Adjacency) -> Vec<(u32, u32)> {
    let up = dominators(adj, back, 0);
    let mut below = vec![vec![]; adj.len()];
    for (x, u) in up.iter().enumerate().skip(1) { below[*u as usize].push(x as u32); }
    // One stands below another if its number lies within the other's.
    let (mut first, mut last, mut n) = (vec![0u32; adj.len()], vec![0u32; adj.len()], 0);
    let mut work = vec![(0u32, false)];
    while let Some((x, done)) = work.pop() {
        if done { last[x as usize] = n; continue; }
        n += 1;
        first[x as usize] = n;
        work.push((x, true));
        work.extend(below[x as usize].iter().map(|y| (*y, false)));
    }
    let under = |a: u32, b: u32| first[b as usize] <= first[a as usize] && first[a as usize] <= last[b as usize];
    (1..adj.len() as u32).filter_map(|y| { let u = up[y as usize]; (back[y as usize].contains(&u) && back[y as usize].iter().all(|p| *p == u || under(*p, y))).then_some((u, y)) }).collect()
}

/// Edges without which the circle falls apart, and the size of the largest
/// circle that is then left (0 if none is), best first. Any other edge leaves
/// it whole.
pub fn single(adj: &Adjacency) -> Vec<((u32, u32), usize)> {
    let back = turned(adj);
    let mut all = bridges(adj, &back);
    all.extend(bridges(&back, adj).into_iter().map(|(a, b)| (b, a)));
    all.sort_unstable();
    all.dedup();
    let mut out: Vec<_> = all.into_par_iter().map_init(|| adj.clone(), |g, (a, b)| {
        let k = g[a as usize].iter().position(|x| *x == b).expect("it is an edge");
        g[a as usize].remove(k);
        let left = strongly_connected(g).iter().map(Vec::len).max().unwrap_or(0);
        g[a as usize].insert(k, b);
        ((a, b), if left > 1 { left } else { 0 })
    }).collect();
    out.sort_by_key(|x| (x.1, x.0));
    out
}

/// A small set of edges without which there is no circle, and whether it is
/// proven that no smaller one exists: up to `exact` nodes it is. Among sets
/// of one size, the one that `cost` favours.
pub fn smallest(adj: &Adjacency, exact: usize, cost: &dyn Fn(u32, u32) -> u64) -> (Vec<(u32, u32)>, bool) {
    if adj.len() <= exact.min(24) { (ordered(adj, cost), true) } else { (greedy(adj, cost), false) }
}
/// The best order of all: `best[s]` is the least that must go when the nodes
/// of `s` stand first.
fn ordered(adj: &Adjacency, cost: &dyn Fn(u32, u32) -> u64) -> Vec<(u32, u32)> {
    let n = adj.len();
    const ONE: u64 = 1 << 40;
    let w: Vec<Vec<(u32, u64)>> = adj.iter().enumerate().map(|(a, v)| v.iter().map(|b| (*b, ONE + cost(a as u32, *b).min(ONE >> 10))).collect()).collect();
    let step = |v: usize, before: u32| w[v].iter().filter(|(b, _)| before & 1 << b != 0).map(|x| x.1).sum::<u64>();
    let mut best = vec![0u64; 1 << n];
    for s in 1u32..1 << n { best[s as usize] = (0..n).filter(|v| s & 1 << v != 0).map(|v| { let r = s & !(1 << v); best[r as usize] + step(v, r) }).min().unwrap(); }
    let (mut s, mut out) = ((1u32 << n) - 1, vec![]);
    while s != 0 {
        let v = (0..n).find(|v| s & 1 << v != 0 && { let r = s & !(1 << v); best[r as usize] + step(*v, r) == best[s as usize] }).unwrap();
        s &= !(1 << v);
        out.extend(adj[v].iter().filter(|b| s & 1 << **b != 0).map(|b| (v as u32, *b)));
    }
    out.sort_unstable();
    out
}
/// Eades, Lin and Smyth: put first what is used least for what it uses, then
/// take back every edge that closes no circle after all.
fn greedy(adj: &Adjacency, cost: &dyn Fn(u32, u32) -> u64) -> Vec<(u32, u32)> {
    let (n, back) = (adj.len(), turned(adj));
    let (mut out, mut inc): (Vec<i64>, Vec<i64>) = (adj.iter().map(|v| v.len() as i64).collect(), back.iter().map(|v| v.len() as i64).collect());
    let mut left: std::collections::BTreeSet<(i64, u32)> = Default::default();
    // Sinks and sources come before all others.
    let key = |out: i64, inc: i64| if inc == 0 { i64::MIN } else if out == 0 { i64::MAX } else { inc - out };
    for i in 0..n { left.insert((key(out[i], inc[i]), i as u32)); }
    let (mut front, mut rear) = (vec![], vec![]);
    while let Some(&(k, _)) = left.first() {
        let end = left.last().copied().filter(|x| x.0 == i64::MAX && k != i64::MIN);
        let (k, x) = end.unwrap_or(*left.first().unwrap());
        left.remove(&(k, x));
        if end.is_some() { rear.push(x); } else { front.push(x); }
        for (near, forward) in [(&adj[x as usize], true), (&back[x as usize], false)] {
            for y in near {
                let i = *y as usize;
                if !left.remove(&(key(out[i], inc[i]), *y)) { continue; }
                if forward { inc[i] -= 1; } else { out[i] -= 1; }
                left.insert((key(out[i], inc[i]), *y));
            }
        }
    }
    let mut at = vec![0usize; n];
    for (i, x) in front.iter().chain(rear.iter().rev()).enumerate() { at[*x as usize] = i; }
    let (mut keep, mut cut): (Adjacency, Vec<(u32, u32)>) = (vec![vec![]; n], vec![]);
    for (a, v) in adj.iter().enumerate() { for b in v { if at[a] < at[*b as usize] { keep[a].push(*b); } else { cut.push((a as u32, *b)); } } }
    // Dear ones first: they are what one would rather not cut.
    cut.sort_by_key(|(a, b)| (std::cmp::Reverse(cost(*a, *b)), *a, *b));
    let mut seen = vec![0u32; n];
    let mut round = 0;
    cut.retain(|(a, b)| {
        round += 1;
        let mut work = vec![*b];
        while let Some(x) = work.pop() {
            if x == *a { return true; }
            if std::mem::replace(&mut seen[x as usize], round) != round { work.extend(&keep[x as usize]); }
        }
        keep[*a as usize].push(*b);
        false
    });
    cut.sort_unstable();
    cut
}

#[cfg(test)]
mod tests {
    use super::*;
    fn circle(g: &Adjacency) -> usize { strongly_connected(g).iter().map(Vec::len).filter(|n| *n > 1).max().unwrap_or(0) }
    fn without(g: &Adjacency, cut: &[(u32, u32)]) -> Adjacency { g.iter().enumerate().map(|(a, v)| v.iter().copied().filter(|b| !cut.contains(&(a as u32, *b))).collect()).collect() }
    /// Against trying everything, on random circles.
    #[test]
    fn cuts_match_the_slow_way() {
        let mut x = 11u64;
        let mut next = |n: usize| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (x % n as u64) as usize };
        let mut proven = 0;
        for round in 0..400 {
            let n = 2 + round % 7;
            let mut g: Adjacency = (0..n).map(|i| vec![((i + 1) % n) as u32]).collect();
            for _ in 0..next(n + 3) { let (a, b) = (next(n), next(n) as u32); if a != b as usize && !g[a].contains(&b) { g[a].push(b); } }
            let edges: Vec<(u32, u32)> = g.iter().enumerate().flat_map(|(a, v)| v.iter().map(move |b| (a as u32, *b))).collect();
            let slow: std::collections::BTreeMap<(u32, u32), usize> = edges.iter().map(|e| (*e, circle(&without(&g, &[*e])))).filter(|x| x.1 < n).collect();
            assert_eq!(single(&g).into_iter().collect::<std::collections::BTreeMap<_, _>>(), slow, "{g:?}");
            let least = (0u32..1 << edges.len()).filter(|s| circle(&without(&g, &(0..edges.len()).filter(|i| s & 1 << i != 0).map(|i| edges[i]).collect::<Vec<_>>())) == 0).map(u32::count_ones).min();
            let (cut, sure) = smallest(&g, 20, &|_, _| 1);
            assert!(sure && circle(&without(&g, &cut)) == 0);
            if edges.len() <= 14 { assert_eq!(Some(cut.len() as u32), least, "{g:?}"); proven += 1; }
            let (some, sure) = smallest(&g, 0, &|_, _| 1);
            assert!(!sure && circle(&without(&g, &some)) == 0 && some.len() >= cut.len());
            for e in &some { assert!(circle(&without(&g, &some.iter().copied().filter(|x| x != e).collect::<Vec<_>>())) > 0, "each one is needed"); }
        }
        assert!(proven > 200);
        // Of two equally small sets, the cheaper one.
        assert_eq!(smallest(&vec![vec![1], vec![0]], 20, &|a, _| if a == 0 { 9 } else { 2 }).0, [(1, 0)]);
    }
}
