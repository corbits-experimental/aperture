//! Folded complexity: the cognitive complexity a function would have if every
//! function with a single caller were inlined into that caller.
//!
//! Extracting a function lowers the complexity of the one it came from and
//! resets the nesting of what moved, though a reader has as much to follow as
//! before. Folding undoes both, in whichever file the new function stands.

use crate::Abilities;
use crate::around::callable;
use aperture_model::*;
use aperture_module_api::*;
use aperture_module_api::tree_sitter::Tree;
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::BTreeMap;
use std::sync::Arc;

/// A function together with the functions inlined into it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Region {
    pub cognitive: f64,
    /// Decision points; extraction never changes their number.
    pub branches: f64,
    pub lines: f64,
    /// Positions in the graph of the functions inlined, without the root.
    pub helpers: Vec<usize>,
}
impl Region {
    /// Files other than the root's that a reader has to open.
    pub fn other_files(&self, g: &CodeGraph, root: usize) -> usize {
        let own = g.at(root);
        self.helpers.iter().map(|h| g.at(*h)).filter(|n| n.path() != own.path()).map(|n| n.path().to_string()).collect::<FxHashSet<_>>().len()
    }
}

/// Which function each single caller absorbs, and how deeply nested the call is.
pub struct Folded { graph: Arc<CodeGraph>, of: Arc<Calls> }
/// What of it can be kept. It must not own the graph: one that somebody owns
/// cannot be patched after an edit and is loaded again.
struct Calls { into: FxHashMap<usize, usize>, helpers: FxHashMap<usize, Vec<(usize, u32)>> }
impl Folded {
    /// Of the whole project; computed once for each state of the index.
    pub fn project(cx: &AnalysisContext) -> Result<Folded> { Ok(Folded { graph: cx.graph()?, of: cx.kept("folded", || Calls::new(cx, None, None))? }) }
    /// The same, but right only about which regions are above this cognitive
    /// complexity. Bounds tell that of most, whose files need not be read.
    pub fn above(cx: &AnalysisContext, most: f64) -> Result<Folded> { Ok(Folded { graph: cx.graph()?, of: cx.kept(&format!("folded above {most}"), || Calls::new(cx, None, Some(most)))? }) }
    /// Inlines only these functions. A change passes those that it adds, which
    /// shows what it extracted without opening the version before.
    pub fn of_helpers(cx: &AnalysisContext, only: &FxHashSet<usize>) -> Result<Folded> { Ok(Folded { graph: cx.graph()?, of: Arc::new(Calls::new(cx, Some(only), None)?) }) }
    /// Is this one inlined into another?
    pub fn is_inlined(&self, function: usize) -> bool { self.of.into.contains_key(&function) }
    pub fn region(&self, function: usize) -> Region { self.of.region(&self.graph, function) }
}
impl Calls {
    fn region(&self, g: &CodeGraph, function: usize) -> Region {
        let mut out = Region::default();
        // A branch costs one more for each level that inlining adds above it.
        let mut open = vec![(function, 0u32, None::<Span>)];
        while let Some((i, depth, around)) = open.pop() {
            let n = g.at(i);
            let of = |m| metric(&n, m).unwrap_or(0.0);
            let branches = (of("complexity") - 1.0).max(0.0);
            out.cognitive += of("cognitive") + depth as f64 * branches;
            out.branches += branches;
            // The lines of a function that stands in its caller count there.
            if !around.is_some_and(|s| s.start <= n.start && n.end <= s.end) { out.lines += of("lines"); }
            if i != function { out.helpers.push(i); }
            for (h, d) in self.helpers.get(&i).into_iter().flatten() {
                let same = g.at(*h).path() == n.path();
                open.push((*h, depth + d, same.then_some(Span { start: n.start, end: n.end })));
            }
        }
        out
    }
    /// How deeply a call is nested, by the function that it calls.
    fn nested(g: &CodeGraph, into: FxHashMap<usize, usize>, depth: impl Fn(usize, usize) -> u32) -> Calls {
        let mut helpers: FxHashMap<usize, Vec<(usize, u32)>> = Default::default();
        for (i, by) in &into { helpers.entry(*by).or_default().push((*i, depth(*i, *by))); }
        // Positions in the graph depend on the order of edits.
        for v in helpers.values_mut() { v.sort_by_key(|(i, _)| g.at(*i).id); }
        Calls { into, helpers }
    }
    fn new(cx: &AnalysisContext, only: Option<&FxHashSet<usize>>, most: Option<f64>) -> Result<Calls> {
        let (graph, uses) = (cx.graph()?, cx.uses()?);
        let g = &*graph;
        let candidates: Vec<usize> = match only {
            Some(l) => { let mut v: Vec<usize> = l.iter().copied().filter(|i| callable(&g.at(*i))).collect(); v.sort_unstable(); v }
            None => g.symbols().filter(|(_, n)| callable(n)).map(|x| x.0).collect(),
        };
        let single: Vec<(usize, usize, Vec<u32>)> = candidates.into_par_iter().filter(|i| !cx.tests.symbol(&g.at(*i))).filter_map(|i| { let (by, sites) = single_caller(cx, &uses, i)?; Some((i, by, sites)) }).collect();
        let mut into: FxHashMap<usize, usize> = single.iter().map(|x| (x.0, x.1)).collect();
        open_rings(g, &mut into);
        // Nesting only matters where something below the call has branches, and
        // where the caller nests at all. That spares reading most files again.
        let mut busy: FxHashSet<usize> = Default::default();
        for (i, _, _) in &single {
            if metric(&g.at(*i), "complexity").unwrap_or(1.0) <= 1.0 { continue; }
            let mut at = *i;
            while busy.insert(at) { match into.get(&at) { Some(up) => at = *up, None => break } }
        }
        // Between no nesting and the deepest of each caller, which are known.
        let deepest = |by: usize| metric(&g.at(by), "nesting").unwrap_or(0.0) as u32;
        let open: Option<FxHashSet<usize>> = most.map(|most| {
            let (least, highest) = (Calls::nested(g, into.clone(), |_, _| 0), Calls::nested(g, into.clone(), |_, by| deepest(by)));
            let roots: Vec<usize> = least.helpers.keys().copied().filter(|i| !into.contains_key(i)).collect();
            roots.into_par_iter().filter(|r| least.region(g, *r).cognitive <= most && highest.region(g, *r).cognitive > most).flat_map_iter(|r| least.region(g, r).helpers).collect()
        });
        let mut calls: BTreeMap<&str, Vec<(usize, usize, &[u32])>> = BTreeMap::new();
        for (i, by, sites) in single.iter().filter(|x| into.contains_key(&x.0) && busy.contains(&x.0) && deepest(x.1) > 0 && open.as_ref().is_none_or(|o| o.contains(&x.0))) { calls.entry(g.at(*by).path()).or_default().push((*i, *by, sites)); }
        let depths: FxHashMap<usize, u32> = calls.into_par_iter().flat_map_iter(|(path, v)| {
            let read = cx.files.source(path).and_then(|s| cx.files.parse(path, &s)).zip(cx.files.vocabulary(path));
            v.into_iter().filter_map(|(i, by, sites)| { let (tree, words) = read.as_ref()?; let n = g.at(by); sites.iter().map(|at| nesting_at(tree, words, Span { start: n.start, end: n.end }, *at)).max().map(|d| (i, d)) }).collect::<Vec<_>>()
        }).collect();
        Ok(Calls::nested(g, into, |i, _| depths.get(&i).copied().unwrap_or(0)))
    }
}

/// The only function that calls this one, and where. `None` if there are
/// several, if a value or an interface may lead to it, or if code outside of
/// any function uses it.
fn single_caller(cx: &AnalysisContext, uses: &crate::Uses, function: usize) -> Option<(usize, Vec<u32>)> {
    let (g, d) = (&*uses.graph, &*uses.dispatch);
    if d.above(function).len() + d.below(function).len() > 0 || d.holder(function).is_some() { return None; }
    let (mut by, mut sites) = (None, vec![]);
    for (e, from) in g.inc(function).filter(|(e, _)| e.kind.is_use() && e.detail() != "import" && e.confidence() > Confidence::Heuristic) {
        let n = g.at(from);
        if from == function || cx.tests.symbol(&n) || cx.tests.file(n.path()) { continue; }
        let caller = if callable(&n) { from } else { uses.within.function(from)? };
        if caller == function { continue; }
        if e.kind != EdgeKind::Calls || by.is_some_and(|b| b != caller) { return None; }
        by = Some(caller);
        sites.push(e.start);
    }
    by.map(|b| (b, sites))
}

/// Functions that only call each other have no root. The one with the smallest
/// id becomes it, so that the answer is the same every time.
fn open_rings(g: &CodeGraph, into: &mut FxHashMap<usize, usize>) {
    let mut starts: Vec<usize> = into.keys().copied().collect();
    starts.sort_by_key(|i| g.at(*i).id);
    let mut done: FxHashSet<usize> = Default::default();
    for s in starts {
        let (mut path, mut at) = (vec![], s);
        let mut here: FxHashSet<usize> = Default::default();
        while !done.contains(&at) && here.insert(at) { path.push(at); match into.get(&at) { Some(up) => at = *up, None => break } }
        if !done.contains(&at) && into.contains_key(&at) && let Some(k) = path.iter().position(|x| *x == at) && let Some(root) = path[k..].iter().min_by_key(|i| g.at(**i).id) { into.remove(root); }
        done.extend(path);
    }
}

/// How many nesting constructs of the function enclose this place. What a
/// construct evaluates before it branches, such as a condition, is outside.
fn nesting_at(tree: &Tree, v: &Vocabulary, function: Span, at: u32) -> u32 {
    const BEFORE: [&str; 8] = ["condition", "value", "left", "right", "initializer", "increment", "update", "subject"];
    let (mut n, mut depth, mut own) = (tree.root_node(), 0, false);
    loop {
        let mut c = n.walk();
        let mut more = c.goto_first_child();
        while more && c.node().end_byte() as u32 <= at { more = c.goto_next_sibling(); }
        if !more || c.node().start_byte() as u32 > at { return depth; }
        let (child, field) = (c.node(), c.field_name());
        let k = n.kind();
        if n.start_byte() as u32 >= function.start && n.end_byte() as u32 <= function.end {
            let first = v.functions.contains(&k) && depth == 0 && !own;
            own |= first;
            // `else if` continues a chain instead of nesting deeper.
            let chain = child.kind() == k && field == Some("alternative") || child.kind() == "else_clause" && child.named_child(0).is_some_and(|x| x.kind() == k && x.end_byte() as u32 > at);
            if v.nesting.contains(&k) && !first && !chain && !field.is_some_and(|f| BEFORE.contains(&f)) { depth += 1; }
        }
        n = child;
    }
}
