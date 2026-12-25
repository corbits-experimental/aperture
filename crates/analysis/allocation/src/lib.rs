//! Allocation sites found in syntax, weighted by the loops around them.
//!
//! This is a static estimate: it finds places worth profiling, not bytes.

use aperture_model::*;
use aperture_module_api::tree_sitter::Tree;
use aperture_core::{Abilities};
use aperture_module_api::*;
use rayon::prelude::*;

pub struct AllocationSites;
impl SyntaxAnalysis for AllocationSites {
    fn id(&self) -> &'static str { "allocation" }
    fn version(&self) -> u32 { 1 }
    fn visit(&self, src: &str, tree: &Tree, v: &Vocabulary, limits: &Limits, f: &mut FileFacts) {
        let nesting = limits.of(&NESTING) as u32;
        let mut order: Vec<u32> = (0..f.defs.len() as u32).filter(|i| f.defs[*i as usize].kind.is_callable()).collect();
        order.sort_by_key(|i| (f.defs[*i as usize].span.start, std::cmp::Reverse(f.defs[*i as usize].span.end)));
        let mut count = vec![(0u32, 0u32); f.defs.len()];
        let (mut next, mut open, mut loops): (usize, Vec<(u32, u32, usize)>, Vec<u32>) = (0, vec![], vec![]);
        let mut c = tree.walk();
        let mut level = 0u32;
        'walk: loop {
            let n = c.node();
            let at = n.start_byte() as u32;
            while loops.last().is_some_and(|e| *e <= at) { loops.pop(); }
            while open.last().is_some_and(|o| o.1 <= at) { open.pop(); }
            while next < order.len() && f.defs[order[next] as usize].span.start <= at {
                let i = order[next];
                open.push((i, f.defs[i as usize].span.end, loops.len()));
                next += 1;
            }
            if n.is_named() && let Some(&(i, _, base)) = open.last() && at > f.defs[i as usize].name_span.end {
                let k = n.kind();
                if v.loops.contains(&k) { loops.push(n.end_byte() as u32); }
                // The callee only: arguments may mention anything.
                let callee = std::cell::LazyCell::new(|| n.child_by_field_name("function").or_else(|| n.child_by_field_name("macro")).or_else(|| n.child_by_field_name("constructor")).and_then(|c| src.get(c.start_byte()..n.end_byte().min(c.end_byte() + 1))).unwrap_or(""));
                let hit = v.allocations.iter().any(|(kind, t)| *kind == k && (t.is_empty() || {
                    let c = *callee;
                    match t.strip_suffix('(') { Some(x) => c == *t || c.strip_suffix('(') == Some(x), None => c.trim_end_matches('(').ends_with(t) }
                }));
                if hit { count[i as usize].0 += 1; if loops.len() > base { count[i as usize].1 += 1; } }
            }
            if level < nesting && c.goto_first_child() { level += 1; continue; }
            loop {
                if c.goto_next_sibling() { break; }
                if !c.goto_parent() { break 'walk; }
                level -= 1;
            }
        }
        for (d, (all, looped)) in f.defs.iter_mut().zip(count) {
            if all > 0 { d.metrics.push(("allocations".into(), all as f64)); }
            if looped > 0 { d.metrics.push(("allocations_in_loops".into(), looped as f64)); }
        }
    }
}

pub struct Allocation;
impl Analysis for Allocation {
    fn manifest(&self) -> Manifest {
        Manifest::new("allocation", "Which functions allocate inside loops or are called from many places? (static estimate)").group("quality").words("memory,performance,clone,heap,loop")
            .param("path", "directory or glob", "").param("limit", "rows", 30u64)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let ok = cx.scope()?;
        let (g, u) = (cx.graph()?, cx.uses()?);
        let items: Vec<_> = g.par_nodes().filter(|(_, n)| n.kind == NodeKind::Symbol && ok(n)).filter_map(|(i, n)| {
            let all = metric(&n, "allocations")?;
            let looped = metric(&n, "allocations_in_loops").unwrap_or(0.0);
            let callers = (g.inc(i).filter(|e| e.0.kind == EdgeKind::Calls).count() + u.dispatched(i).count()) as f64;
            Some(rank(&n, ((all + 9.0 * looped) * (1.0 + callers).log2().max(1.0) * 10.0).round() / 10.0, [("sites", all.into()), ("in_loops", looped.into()), ("call_sites", callers.into())]))
        }).collect();
        Ok(Report::ranking("Allocation pressure", "score", items, cx.params.usize("limit")).note("score = (sites + 9 × sites in loops) × log2(1 + call sites). Confirm with a profiler."))
    }
}
