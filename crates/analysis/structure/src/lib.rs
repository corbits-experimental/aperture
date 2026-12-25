//! The shape of the whole: which files belong together, how far a change can
//! spread, and where the structure is strained.

mod smells;
pub use smells::{DirectoryCycles, HubDirectories, HubFiles, LargeDirectories, Smells, UnstableDependencies};

use aperture_model::*;
use aperture_core::{Abilities};
use aperture_module_api::*;
use rayon::prelude::*;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

fn dir(p: &str) -> &str { p.rsplit_once('/').map_or(".", |x| x.0) }
/// Is one directory inside the other? Code and its own parts belong together.
/// The top directory holds everything, so it does not count.
fn nested(a: &str, b: &str) -> bool { let within = |x: &str, y: &str| y != "." && x.strip_prefix(y).is_some_and(|r| r.is_empty() || r.starts_with('/')); within(a, b) || within(b, a) }

/// Files and what they depend on, as positions in `files`.
struct Files<'a> { files: Vec<Node<'a>>, links: Vec<(u32, u32, f64)> }
fn load<'a>(cx: &AnalysisContext, g: &'a CodeGraph, tests: bool) -> Result<Files<'a>> { load_from(cx, g, cx.params.str("path"), tests) }
fn load_from<'a>(cx: &AnalysisContext, g: &'a CodeGraph, path: &str, tests: bool) -> Result<Files<'a>> {
    let ok = cx.scope_of(path)?;
    let mut ids: Vec<usize> = g.files().filter(|(_, n)| ok(n) && !n.lang().is_empty() && (tests || !cx.tests.file(n.path()))).map(|x| x.0).collect();
    // By name: positions in the graph depend on the order of edits.
    ids.sort_by(|a, b| g.at(*a).path().cmp(g.at(*b).path()));
    let at: BTreeMap<usize, u32> = ids.iter().enumerate().map(|(i, x)| (*x, i as u32)).collect();
    let mut links: Vec<(u32, u32, f64)> = cx.file_links()?.iter().filter_map(|(a, b, w)| Some((*at.get(a)?, *at.get(b)?, *w))).collect();
    links.sort_by_key(|l| (l.0, l.1));
    Ok(Files { files: ids.iter().map(|i| g.at(*i)).collect(), links })
}

/// Groups that are linked more among themselves than chance would have it
/// (Louvain), then split where a group is not connected. Nodes are visited in
/// order and ties go to the lowest group, so the result is always the same.
pub fn louvain(n: usize, links: &[(u32, u32, f64)], resolution: f64) -> Vec<u32> {
    let mut of: Vec<u32> = (0..n as u32).collect();
    let mut w: BTreeMap<(u32, u32), f64> = BTreeMap::new();
    for (a, b, x) in links { *w.entry((*a.min(b), *a.max(b))).or_default() += x; }
    let mut size = n;
    loop {
        let mut adj = vec![vec![]; size];
        let (mut degree, mut total) = (vec![0.0; size], 0.0);
        for ((a, b), x) in &w {
            total += x;
            degree[*a as usize] += x;
            degree[*b as usize] += x;
            if a != b { adj[*a as usize].push((*b, *x)); adj[*b as usize].push((*a, *x)); }
        }
        if total == 0.0 { break; }
        let mut com: Vec<u32> = (0..size as u32).collect();
        let mut sum = degree.clone();
        let mut near = vec![0.0; size];
        let mut any = false;
        for _ in 0..50 {
            let mut moved = false;
            for i in 0..size {
                let mut seen = vec![];
                for (j, x) in &adj[i] { let c = com[*j as usize] as usize; if near[c] == 0.0 { seen.push(c); } near[c] += x; }
                let old = com[i] as usize;
                sum[old] -= degree[i];
                let gain = |c: usize| near[c] - resolution * degree[i] * sum[c] / (2.0 * total);
                let (mut best, mut top) = (old, gain(old));
                seen.sort_unstable();
                for c in &seen { let x = gain(*c); if x > top + 1e-10 { (best, top) = (*c, x); } }
                for c in seen { near[c] = 0.0; }
                sum[best] += degree[i];
                if best != old { com[i] = best as u32; moved = true; any = true; }
            }
            if !moved { break; }
        }
        if !any { break; }
        let names: BTreeSet<u32> = com.iter().copied().collect();
        let short: BTreeMap<u32, u32> = names.into_iter().enumerate().map(|(i, c)| (c, i as u32)).collect();
        for c in &mut of { *c = short[&com[*c as usize]]; }
        let mut next = BTreeMap::new();
        for ((a, b), x) in w { let (a, b) = (short[&com[a as usize]], short[&com[b as usize]]); *next.entry((a.min(b), a.max(b))).or_default() += x; }
        (w, size) = (next, short.len());
    }
    // Connected parts within each group, numbered by their first member.
    let mut adj = vec![vec![]; n];
    for (a, b, _) in links { if of[*a as usize] == of[*b as usize] { adj[*a as usize].push(*b); adj[*b as usize].push(*a); } }
    let mut out = vec![u32::MAX; n];
    let mut k = 0;
    for s in 0..n {
        if out[s] != u32::MAX { continue; }
        out[s] = k;
        let mut work = vec![s];
        while let Some(i) = work.pop() { for j in &adj[i] { if out[*j as usize] == u32::MAX { out[*j as usize] = k; work.push(*j as usize); } } }
        k += 1;
    }
    out
}
pub fn modularity(links: &[(u32, u32, f64)], of: &[u32]) -> f64 {
    let total: f64 = links.iter().map(|l| l.2).sum();
    if total == 0.0 { return 0.0; }
    let (mut inside, mut degree) = (0.0, BTreeMap::<u32, f64>::new());
    for (a, b, w) in links { let (a, b) = (of[*a as usize], of[*b as usize]); if a == b { inside += w; } *degree.entry(a).or_default() += w; *degree.entry(b).or_default() += w; }
    inside / total - degree.values().map(|d| (d / (2.0 * total)).powi(2)).sum::<f64>()
}

pub struct Communities;
impl Analysis for Communities {
    fn manifest(&self) -> Manifest {
        Manifest::new("communities", "Which files really belong together, whatever their directories say, and which files sit in the wrong place?").group("structure").words("clusters,modules,Louvain,misplaced file")
            .param("path", "directory or glob", "").param("tests", "include test files", false).param("resolution", "above 1 gives more, smaller groups", 1.0).param("limit", "rows per section", 30u64)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let g = cx.graph()?;
        let f = load(cx, &g, cx.params.bool("tests"))?;
        let (n, limit, res) = (f.files.len(), cx.params.usize("limit"), cx.params.f64("resolution"));
        if !(res > 0.0 && res.is_finite()) { return Err(Error::invalid("resolution must be above 0")); }
        let of = louvain(n, &f.links, res);
        let mut groups: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for (i, c) in of.iter().enumerate() { groups.entry(*c).or_default().push(i); }
        let (mut inside, mut out, mut pull) = (vec![0.0; groups.len()], vec![0.0; groups.len()], vec![0.0; n]);
        // Per file, how strongly it is tied to each directory.
        let mut ties: Vec<BTreeMap<&str, (f64, u32)>> = vec![BTreeMap::new(); n];
        for (a, b, w) in &f.links {
            let (a, b) = (*a as usize, *b as usize);
            if of[a] == of[b] { inside[of[a] as usize] += w; pull[a] += w; pull[b] += w; } else { out[of[a] as usize] += w; out[of[b] as usize] += w; }
            for (x, y) in [(a, b), (b, a)] { let e = ties[x].entry(dir(f.files[y].path())).or_default(); e.0 += w; e.1 += 1; }
        }
        let alone = groups.values().filter(|m| m.len() == 1).count();
        let mut order: Vec<(&u32, &Vec<usize>)> = groups.iter().filter(|g| g.1.len() > 1).collect();
        order.sort_by_key(|g| (std::cmp::Reverse(g.1.len()), *g.0));
        let rows = order.iter().take(limit).map(|(c, m)| {
            let mut dirs: BTreeMap<&str, usize> = BTreeMap::new();
            for i in *m { *dirs.entry(dir(f.files[*i].path())).or_default() += 1; }
            let mut d: Vec<(&str, usize)> = dirs.into_iter().collect();
            d.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
            let mut top = (*m).clone();
            top.sort_by(|a, b| pull[*b].total_cmp(&pull[*a]).then(a.cmp(b)));
            let c = **c as usize;
            vec![json!(m.len()), json!(thousandths(inside[c] / (inside[c] + out[c]).max(f64::MIN_POSITIVE))), json!(d.iter().take(3).map(|(d, n)| format!("{d} ({n})")).collect::<Vec<_>>().join(", ")), json!(d.len()), json!(top.iter().take(3).map(|i| f.files[*i].path()).collect::<Vec<_>>().join(", "))]
        }).collect();
        let table = Report { omitted: order.len().saturating_sub(limit) as u64, ..Report::new("Groups", Shape::Table { columns: ["files", "cohesion", "mostly in", "directories", "held together by"].map(String::from).to_vec(), rows }) }
            .note("cohesion = share of a group's ties that stay inside it.");
        let mut stray = vec![];
        for (i, t) in ties.iter().enumerate() {
            let here = dir(f.files[i].path());
            let own = t.get(here).map_or(0.0, |x| x.0);
            let Some((d, (w, k))) = t.iter().filter(|x| !nested(x.0, here)).max_by(|a, b| a.1.0.total_cmp(&b.1.0).then(b.0.cmp(a.0))) else { continue };
            let all: f64 = t.values().map(|x| x.0).sum();
            // Everybody uses a shared helper; that does not make it theirs.
            if *k >= 3 && *w >= all * 0.6 && *w >= own * 3.0 { stray.push(rank(&f.files[i], thousandths(w / all), [("tied_to", json!(d)), ("files_there", json!(k)), ("ties_at_home", json!(thousandths(own / all)))])); }
        }
        Ok(Report::new("Communities", Shape::Sections { sections: vec![table, Report::ranking("Files tied to another directory more than to their own", "share", stray, limit)] })
            .note(format!("{n} files; {} groups; {alone} files stand alone; modularity {:.2} (0 is no structure, above 0.3 is clear). Ties are imports and uses, guesses left out.", order.len(), modularity(&f.links, &of))))
    }
}

/// For each node, how many nodes it reaches, itself included.
pub fn reach(adj: &Adjacency) -> Vec<u32> {
    let comps = strongly_connected(adj);
    let mut of = vec![0u32; adj.len()];
    for (c, m) in comps.iter().enumerate() { for i in m { of[*i as usize] = c as u32; } }
    // Components come with everything they depend on before them.
    let next: Vec<Vec<u32>> = comps.iter().enumerate().map(|(c, m)| m.iter().flat_map(|i| &adj[*i as usize]).map(|j| of[*j as usize]).filter(|d| *d != c as u32).collect::<BTreeSet<_>>().into_iter().collect()).collect();
    // A block of targets at a time keeps memory small on large projects.
    const WORDS: usize = 32;
    let sums = (0..comps.len().div_ceil(WORDS * 64)).into_par_iter().map(|block| {
        let first = block * WORDS * 64;
        let mut bits = vec![[0u64; WORDS]; comps.len()];
        let mut sum = vec![0u32; comps.len()];
        for c in first..comps.len() {
            let mut b = [0u64; WORDS];
            for d in &next[c] { for (x, y) in b.iter_mut().zip(&bits[*d as usize]) { *x |= y; } }
            if c - first < WORDS * 64 { b[(c - first) / 64] |= 1 << ((c - first) % 64); }
            for (k, x) in b.iter().enumerate() { let mut x = *x; while x != 0 { sum[c] += comps[first + k * 64 + x.trailing_zeros() as usize].len() as u32; x &= x - 1; } }
            bits[c] = b;
        }
        sum
    }).reduce(|| vec![0; comps.len()], |mut a, b| { for (x, y) in a.iter_mut().zip(b) { *x += y; } a });
    of.iter().map(|c| sums[*c as usize]).collect()
}

fn depends(f: &Files) -> Adjacency {
    let mut adj: Adjacency = vec![vec![]; f.files.len()];
    for (a, b, _) in &f.links { adj[*a as usize].push(*b); }
    adj
}
fn turned(adj: &Adjacency) -> Adjacency {
    let mut t = vec![vec![]; adj.len()];
    for (a, v) in adj.iter().enumerate() { for b in v { t[*b as usize].push(a as u32); } }
    t
}

pub struct Architecture;
impl Analysis for Architecture {
    fn manifest(&self) -> Manifest {
        Manifest::new("architecture", "How far does a change spread on average, how large is the cyclic core, and which files are core, shared, control or peripheral?").group("structure").words("propagation cost,core periphery")
            .param("path", "directory or glob", "").param("tests", "include test files", false).param("limit", "rows", 25u64)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let g = cx.graph()?;
        let f = load(cx, &g, cx.params.bool("tests"))?;
        let n = f.files.len();
        if n == 0 { return Err(Error::not_found("source files under this path")); }
        let adj = depends(&f);
        let (down, up) = (reach(&adj), reach(&turned(&adj)));
        let mut cycles: Vec<Vec<u32>> = strongly_connected(&adj).into_iter().filter(|c| c.len() > 1).collect();
        cycles.sort_by_key(|c| (std::cmp::Reverse(c.len()), c.iter().min().copied()));
        let core: BTreeSet<u32> = cycles.first().into_iter().flatten().copied().collect();
        let cost = down.iter().map(|x| *x as f64).sum::<f64>() / (n * n) as f64;
        let (hd, hu) = if core.is_empty() { let mid = |v: &[u32]| { let mut v = v.to_vec(); v.sort_unstable(); v[n / 2] }; (mid(&down).max(2), mid(&up).max(2)) } else { let i = *core.iter().next().unwrap() as usize; (down[i], up[i]) };
        let role = |i: usize| match (core.contains(&(i as u32)), up[i] >= hu, down[i] >= hd) { (true, ..) => "core", (_, true, false) => "shared", (_, false, true) => "control", (_, false, false) => "peripheral", _ => "connected" };
        let mut roles: BTreeMap<&str, usize> = BTreeMap::new();
        for i in 0..n { *roles.entry(role(i)).or_default() += 1; }
        let pct = |x: usize| format!("{:.1}%", x as f64 * 100.0 / n as f64);
        let mut rows = vec![
            vec![json!("files"), json!(n), json!("")],
            vec![json!("direct dependencies per file"), json!(thousandths(adj.iter().map(|a| a.len()).sum::<usize>() as f64 / n as f64)), json!("")],
            vec![json!("propagation cost"), json!(format!("{:.1}%", cost * 100.0)), json!("average share of files that a random change can reach, itself included")],
            vec![json!("files in cycles"), json!(pct(cycles.iter().map(|c| c.len()).sum())), json!(format!("{} separate cycles", cycles.len()))],
            vec![json!("largest cycle"), json!(core.len()), json!(pct(core.len()))],
        ];
        for (r, why) in [("core", "in the largest cycle"), ("shared", "much depends on it, it depends on little"), ("control", "it depends on much, little depends on it"), ("peripheral", "neither"), ("connected", "much depends on it and it depends on much")] { if let Some(k) = roles.get(r) { rows.push(vec![json!(format!("{r} files")), json!(k), json!(format!("{}; {why}", pct(*k)))]); } }
        let items = (0..n).map(|i| rank(&f.files[i], thousandths(up[i] as f64 / n as f64), [("reached_files", json!(up[i])), ("depends_on", json!(down[i])), ("role", json!(role(i)))]));
        Ok(Report::new("Architecture", Shape::Sections { sections: vec![Report::new("Summary", Shape::Table { columns: ["measure", "value", "meaning"].map(String::from).to_vec(), rows }), Report::ranking("Files whose change can reach the most", "share of files", items, cx.params.usize("limit"))] })
            .note("Follows imports and uses, guesses left out, directly and indirectly. An upper bound: a change usually stops much earlier."))
    }
}

/// How often shortest paths between other nodes run through each node
/// (Brandes), from evenly spaced starting points when there are many.
pub fn betweenness(adj: &Adjacency, samples: usize) -> Vec<f64> {
    let n = adj.len();
    let starts: Vec<usize> = if n <= samples { (0..n).collect() } else { (0..samples).map(|k| k * n / samples).collect() };
    // Fixed parts, added in order: the same sum on every run.
    let parts: Vec<Vec<f64>> = starts.par_chunks(starts.len().div_ceil(16).max(1)).map(|c| {
        let mut total = vec![0.0; n];
        let (mut dist, mut ways, mut dep) = (vec![u32::MAX; n], vec![0.0f64; n], vec![0.0f64; n]);
        for s in c {
            let mut order = vec![*s as u32];
            (dist[*s], ways[*s]) = (0, 1.0);
            let mut k = 0;
            while k < order.len() {
                let i = order[k] as usize;
                k += 1;
                for j in &adj[i] { let j = *j as usize; if dist[j] == u32::MAX { dist[j] = dist[i] + 1; order.push(j as u32); } if dist[j] == dist[i] + 1 { ways[j] += ways[i]; } }
            }
            for i in order.iter().rev().map(|i| *i as usize) {
                for j in adj[i].iter().map(|j| *j as usize) { if dist[j] == dist[i] + 1 { dep[i] += ways[i] / ways[j] * (1.0 + dep[j]); } }
                if i != *s { total[i] += dep[i]; }
            }
            for i in order { (dist[i as usize], ways[i as usize], dep[i as usize]) = (u32::MAX, 0.0, 0.0); }
        }
        total
    }).collect();
    let mut out = vec![0.0; n];
    for p in parts { for (x, y) in out.iter_mut().zip(p) { *x += y; } }
    let scale = starts.len() as f64 * (n.max(3) - 2) as f64;
    out.iter().map(|x| x / scale).collect()
}

const STARTS: Limit = Limit::new("bridge_starts", 1_000, "Files from which shortest paths are counted for `bridges`; in a larger project the shares are estimates.").within(1, 10_000_000);
pub const LIMITS: &[&Limit] = &[&STARTS];

pub struct Bridges;
impl Analysis for Bridges {
    fn manifest(&self) -> Manifest {
        Manifest::new("bridges", "Which files connect parts of the project that otherwise have little to do with each other? (betweenness)").group("structure").words("betweenness,bottleneck,connector")
            .param("path", "directory or glob", "").param("tests", "include test files", false).param("limit", "rows", 25u64)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let g = cx.graph()?;
        let f = load(cx, &g, cx.params.bool("tests"))?;
        let mut adj: Adjacency = vec![vec![]; f.files.len()];
        for (a, b, _) in &f.links { adj[*a as usize].push(*b); adj[*b as usize].push(*a); }
        for a in &mut adj { a.sort_unstable(); a.dedup(); }
        let most = cx.limit(&STARTS);
        let v = betweenness(&adj, most);
        let of = louvain(f.files.len(), &f.links, 1.0);
        let items = v.iter().enumerate().filter(|x| *x.1 > 0.0).map(|(i, x)| rank(&f.files[i], thousandths(*x), [("neighbours", json!(adj[i].len())), ("groups_joined", json!(adj[i].iter().map(|j| of[*j as usize]).collect::<BTreeSet<_>>().len()))]));
        let r = Report::ranking("Files that bridge the project", "share of paths", items, cx.params.usize("limit")).note("Share of shortest paths between two other files that pass through this one; dependencies count in both directions.");
        Ok(if f.files.len() > most { r.note(format!("Estimated from {most} starting files; `bridge_starts` under [limits] sets how many.")) } else { r })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_cliques_joined_by_one_link() {
        let mut l = vec![];
        for b in [0u32, 4] { for i in 0..4 { for j in i + 1..4 { l.push((b + i, b + j, 1.0)); } } }
        l.push((3, 4, 1.0));
        let of = louvain(9, &l, 1.0);
        assert_eq!(of, [0, 0, 0, 0, 1, 1, 1, 1, 2]);
        // By hand: 12/13 inside, both halves have degree 13 of 26.
        assert!((modularity(&l, &of) - (12.0 / 13.0 - 0.5)).abs() < 1e-12);
        assert_eq!(louvain(3, &[], 1.0), [0, 1, 2]);
    }
    /// Against plain search, on graphs with cycles and more than one block.
    #[test]
    fn reach_and_betweenness_match_the_slow_way() {
        let mut x = 7u64;
        let mut next = |n: u64| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x % n };
        for (n, m) in [(1, 0), (40, 60), (60, 45), (2500, 2600)] {
            let mut adj: Adjacency = vec![vec![]; n];
            for _ in 0..m { let (a, b) = (next(n as u64) as usize, next(n as u64) as u32); if a != b as usize { adj[a].push(b); } }
            for a in &mut adj { a.sort_unstable(); a.dedup(); }
            let slow: Vec<u32> = (0..n).map(|s| { let mut seen = BTreeSet::from([s as u32]); let mut w = vec![s as u32]; while let Some(i) = w.pop() { for j in &adj[i as usize] { if seen.insert(*j) { w.push(*j); } } } seen.len() as u32 }).collect();
            assert_eq!(reach(&adj), slow);
            if n > 100 { continue; }
            // Count paths by length for every pair.
            let ways = |s: usize| { let (mut d, mut c) = (vec![usize::MAX; n], vec![0f64; n]); (d[s], c[s]) = (0, 1.0); for l in 0..n { for i in 0..n { if d[i] == l { for j in &adj[i] { let j = *j as usize; if d[j] == usize::MAX { d[j] = l + 1; } if d[j] == l + 1 { c[j] += c[i]; } } } } } (d, c) };
            let all: Vec<_> = (0..n).map(ways).collect();
            let fast = betweenness(&adj, 1000);
            for v in 0..n {
                let mut sum = 0.0;
                for s in 0..n { for t in 0..n { if s != t && s != v && t != v && all[s].0[t] != usize::MAX && all[s].0[v] != usize::MAX && all[v].0[t] != usize::MAX && all[s].0[v] + all[v].0[t] == all[s].0[t] { sum += all[s].1[v] * all[v].1[t] / all[s].1[t]; } } }
                assert!((fast[v] - sum / (n * (n.max(3) - 2)) as f64).abs() < 1e-9);
            }
        }
    }
}
