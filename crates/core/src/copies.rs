//! Which functions are copies of each other, whatever their names?

use aperture_model::*;
use aperture_module_api::*;
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};

const PAIRS: Limit = Limit::new("clone_pairs", 200, "Functions that each one is compared with for each hash they share, the next smaller ones first.").within(1, 10_000_000);
pub(crate) const LIMIT: &Limit = &PAIRS;
/// Similarity from which one counts as a copy, unless a tool lets its user say.
pub const ALIKE: f64 = 0.85;
/// Tokens below which a likeness says nothing.
pub const LEAST: usize = 50;

/// A function and what tells its form.
pub struct Form<'a> { pub node: Node<'a>, /// In tokens.
    pub size: u32, shape: u64, prints: Vec<u32> }
impl Form<'_> {
    pub fn same(&self, o: &Form) -> bool { self.shape == o.shape }
    /// From 0 to 1; below 1 it is estimated.
    pub fn like(&self, o: &Form) -> f64 { if self.same(o) { 1.0 } else { self.prints.iter().zip(&o.prints).filter(|(a, b)| a == b).count() as f64 / self.prints.len() as f64 } }
    fn holds(&self, o: &Form) -> bool { self.node.path() == o.node.path() && self.node.start <= o.node.start && o.node.end <= self.node.end }
}
/// The functions that are large enough to compare, the largest first.
pub fn forms<'a>(cx: &AnalysisContext, g: &'a CodeGraph, least: usize, ok: impl Fn(&Node<'_>) -> bool) -> Vec<Form<'a>> {
    let mut by: FxHashMap<&str, Vec<Node<'a>>> = FxHashMap::default();
    for (_, n) in g.symbols().filter(|(_, n)| SymbolKind::parse(n.sub()).is_some_and(|k| k.is_callable()) && ok(n)) { by.entry(n.path()).or_default().push(n); }
    let mut v: Vec<Form> = by.into_par_iter().flat_map_iter(|(p, v)| {
        let f = cx.files.facts(p);
        v.into_iter().filter_map(|n| {
            let d = f.as_ref()?.defs.iter().find(|d| d.name_span.start == n.name_start() && d.name == n.name())?;
            (d.nodes as usize >= least && !d.fingerprint.is_empty()).then(|| Form { node: n, prints: d.fingerprint.clone(), size: d.nodes, shape: d.shape_hash })
        }).collect::<Vec<_>>()
    }).collect();
    v.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| (&a.node.path(), a.node.start).cmp(&(&b.node.path(), b.node.start))));
    v
}
/// The one most like it, if any is a copy: of the same language, and neither
/// more than twice as large as the other.
pub fn closest<'f, 'a>(f: &Form, all: &'f [Form<'a>], least: f64) -> Option<(f64, &'f Form<'a>)> {
    all.par_iter().filter(|o| o.node.id != f.node.id && o.node.lang() == f.node.lang() && o.size <= f.size * 2 && f.size <= o.size * 2).map(|o| (f.like(o), o)).filter(|x| x.0 >= least)
        .max_by(|a, b| a.0.total_cmp(&b.0).then(a.1.same(f).cmp(&b.1.same(f))).then_with(|| (&b.1.node.path(), b.1.node.start).cmp(&(&a.1.node.path(), a.1.node.start))))
}
/// Copies, each group around its largest member so that likeness never chains:
/// that one, and the others with how like it they are.
pub fn groups(cx: &AnalysisContext, all: &[Form], least: f64) -> Vec<(usize, Vec<(usize, f64)>)> {
    // Near copies share at least one band of two hashes with high
    // probability. One band after another, and only pairs that are alike
    // are kept: candidates are many times as many.
    let pairs = cx.limit(&PAIRS);
    let mut near: Vec<(u32, u32)> = vec![];
    for b in 0..all.iter().map(|d| d.prints.len().div_ceil(2)).max().unwrap_or(0) {
        let mut band: Vec<([u32; 2], u32)> = all.iter().enumerate().filter_map(|(i, d)| Some(([*d.prints.get(2 * b)?, *d.prints.get(2 * b + 1)?], i as u32))).collect();
        band.par_sort_unstable();
        near.par_extend((0..band.len()).into_par_iter().flat_map_iter(|k| {
            let (w, i) = band[k];
            let d = &all[i as usize];
            band[k + 1..].iter().take(pairs).take_while(move |x| x.0 == w).filter(move |x| { let e = &all[x.1 as usize]; d.like(e) >= least && !d.holds(e) }).map(move |x| (i, x.1))
        }));
        near.par_sort_unstable();
        near.dedup();
    }
    let mut used = FxHashSet::default();
    let mut out = vec![];
    for (i, d) in all.iter().enumerate() {
        if used.contains(&(i as u32)) { continue; }
        let from = near.partition_point(|x| x.0 < i as u32);
        let group: Vec<(usize, f64)> = near[from..].iter().take_while(|x| x.0 == i as u32).filter(|x| !used.contains(&x.1)).map(|x| (x.1 as usize, d.like(&all[x.1 as usize]))).collect();
        if group.is_empty() { continue; }
        used.extend(group.iter().map(|g| g.0 as u32));
        out.push((i, group));
    }
    out
}
