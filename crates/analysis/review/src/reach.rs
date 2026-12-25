//! How far a change goes: symbols, files and tests that depend on it.

use crate::titled;
use aperture_model::*;
use aperture_module_api::*;
use rayon::prelude::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Everything that uses `start`, directly or not: steps away and how likely
/// the whole chain is real.
fn users_of(g: &CodeGraph, start: &[usize], depth: u32) -> BTreeMap<usize, (u32, f64)> {
    let mut dist: BTreeMap<usize, (u32, f64)> = start.iter().map(|i| (*i, (0, 1.0))).collect();
    let mut level = start.to_vec();
    for d in 1..=depth {
        let mut next = BTreeSet::new();
        for i in level {
            let p = dist[&i].1;
            for (e, j) in g.inc(i).filter(|e| e.0.kind.is_use() && e.0.detail() != "import") {
                let q = p * trust(e.confidence());
                match dist.get_mut(&j) { None => { dist.insert(j, (d, q)); next.insert(j); } Some(x) if x.0 == d && x.1 < q => x.1 = q, _ => {} }
            }
        }
        level = next.into_iter().collect();
    }
    dist
}
pub(crate) const DEPTH: Limit = Limit::new("dependent_steps", 6, "Steps from use to use through which code counts as depending on a change, or as reached by a test.").within(1, 1_000);
/// For each symbol, how many others very likely depend on it.
fn dependents(g: &CodeGraph, of: &[Option<usize>], depth: usize) -> Vec<usize> {
    of.par_iter().map_init(|| vec![0.0f64; g.len()], |best, s| {
        let Some(s) = *s else { return 0 };
        best[s] = 1.0;
        let (mut seen, mut level) = (vec![s], vec![s]);
        for _ in 0..depth {
            let mut next = vec![];
            for i in level {
                let p = best[i];
                for (e, j) in g.inc(i).filter(|e| e.0.kind.is_use() && e.0.detail() != "import") {
                    let q = p * trust(e.confidence());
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
fn tested(t: &Tests, g: &CodeGraph, depth: usize) -> Vec<bool> {
    let mut seen: Vec<bool> = g.nodes().map(|n| n.1).map(|n| matches!(n.kind, NodeKind::Symbol | NodeKind::File) && t.symbol(&n)).collect();
    let mut level: Vec<usize> = (0..seen.len()).filter(|i| seen[*i]).collect();
    for _ in 0..depth { let mut next = vec![]; for i in level { for (e, j) in g.out(i) { if e.kind.is_use() && e.detail() != "import" && !seen[j] { seen[j] = true; next.push(j); } } } level = next; }
    seen
}

/// The change and all that depends on it, computed once per request.
struct Reach { g: Arc<CodeGraph>, c: Arc<Change>, users: BTreeMap<usize, (u32, f64)>, paths: BTreeSet<String> }
fn reach(cx: &AnalysisContext) -> Result<Arc<Reach>> {
    cx.shared(&format!("reach {:?}", (cx.params.str("from"), cx.params.str("to"))), || {
        let (g, c) = (cx.graph()?, cx.change()?);
        // Moving code changes no behaviour, though it may break imports.
        let start: Vec<usize> = c.all.symbols.iter().filter(|s| s.change != "moved").filter_map(|s| g.idx(s.id?)).collect();
        Ok(Reach { users: users_of(&g, &start, cx.limit(&DEPTH) as u32), paths: c.all.files.iter().flat_map(|f| [Some(f.path.clone()), f.old_path.clone()]).flatten().collect(), g, c })
    })
}

pub struct ChangedSymbols;
impl Analysis for ChangedSymbols {
    fn manifest(&self) -> Manifest { Manifest::new("changed-symbols", "Which functions and types did this change touch, and how much depends on each?").of_change().param("limit", "rows", 200u64).part_of("review") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (c, g, limit) = (cx.change()?, cx.graph()?, cx.params.usize("limit"));
        let at: Vec<Option<usize>> = c.all.symbols.iter().map(|s| s.id.and_then(|i| g.idx(i))).collect();
        let mut sym: Vec<(usize, Vec<Value>)> = c.all.symbols.iter().zip(dependents(&g, &at, cx.limit(&DEPTH))).map(|(s, all)| {
            let x = if s.complexity.0 == s.complexity.1 { json!(s.complexity.1) } else { json!(format!("{} → {}", s.complexity.0, s.complexity.1)) };
            (all, vec![json!(s.change), json!(s.kind), json!(s.name), json!(match s.line { Some(l) => format!("{}:{l}", s.path), None => s.path.clone() }), json!(s.references), json!(all), x])
        }).collect();
        sym.sort_by_key(|b| std::cmp::Reverse(b.0));
        Ok(titled(cx, &c, Report { omitted: sym.len().saturating_sub(limit) as u64, ..Report::new("Changed symbols, most depended on first", Shape::Table { columns: ["change", "kind", "symbol", "at", "uses", "likely dependents", "complexity"].map(String::from).to_vec(), rows: sym.into_iter().take(limit).map(|s| s.1).collect() }) }))
    }
}

/// Files that depend on the change without being part of it.
pub struct ChangeReach;
impl Analysis for ChangeReach {
    fn manifest(&self) -> Manifest { Manifest::new("change-reach", "Which other files depend on what this change touches?").of_change().param("limit", "rows", 200u64).part_of("review") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let r = reach(cx)?;
        let g = &r.g;
        let mut by: BTreeMap<&str, (f64, u32, usize, usize)> = BTreeMap::new();
        for (i, (d, p)) in r.users.iter().filter(|(_, d)| d.0 > 0) {
            let n = &g.at(*i);
            if r.paths.contains(n.path()) || cx.tests.symbol(n) { continue; }
            let e = by.entry(n.path()).or_insert((0.0, *d, 0, *i));
            e.2 += 1;
            if (p / *d as f64, std::cmp::Reverse(n.id)) > (e.0, std::cmp::Reverse(g.at(e.3).id)) { (e.0, e.1, e.3) = (p / *d as f64, *d, *i); }
        }
        let files = by.len();
        let items = by.into_iter().map(|(p, (l, d, n, i))| RankItem { label: p.into(), value: thousandths(l), at: location(&g.at(i)), extra: [("steps".to_string(), json!(d)), ("symbols".into(), json!(n))].into_iter().collect() });
        Ok(titled(cx, &r.c, Report::ranking("Other files this reaches", "likelihood", items, cx.params.usize("limit")).note(format!("{files} files outside the change depend on what changed."))))
    }
}

/// Test files, nearest first; then those that only import what changed.
pub struct AffectedTests;
impl Analysis for AffectedTests {
    fn manifest(&self) -> Manifest { Manifest::new("affected-tests", "Which tests should run for this change?").of_change().param("limit", "rows", 200u64).part_of("review") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (r, t) = (reach(cx)?, cx.tests);
        let g = &r.g;
        let mut best: BTreeMap<&str, (f64, u32, usize)> = BTreeMap::new();
        for (i, (d, p)) in &r.users {
            let n = &g.at(*i);
            if !t.symbol(n) || n.path().is_empty() { continue; }
            let e = best.entry(n.path()).or_insert((0.0, *d, *i));
            if (*p, std::cmp::Reverse((*d, n.id))) > (e.0, std::cmp::Reverse((e.1, g.at(e.2).id))) { *e = (*p, *d, *i); }
        }
        let mut items: Vec<RankItem> = best.iter().map(|(p, (l, d, i))| RankItem { label: p.to_string(), value: thousandths(*l), at: location(&g.at(*i)), extra: [("steps".to_string(), json!(d)), ("because".into(), json!(if *d == 0 { "it changed".to_string() } else { format!("{} uses changed code", if g.at(*i).qname().is_empty() { "the file" } else { g.at(*i).qname() }) }))].into_iter().collect() }).collect();
        for (i, n) in g.files().filter(|(_, n)| r.paths.contains(n.path())) {
            if t.file(n.path()) && !best.contains_key(n.path()) { best.insert(n.path(), (1.0, 0, i)); items.push(RankItem { label: n.path().to_string(), value: 1.0, at: location(&n), extra: [("steps".to_string(), json!(0)), ("because".into(), json!("it changed"))].into_iter().collect() }); }
            for (_, j) in g.inc(i).filter(|e| e.0.kind == EdgeKind::Imports) {
                let user = &g.at(j);
                if t.file(user.path()) && !best.contains_key(user.path()) { best.insert(user.path(), (0.1, 1, j)); items.push(RankItem { label: user.path().to_string(), value: 0.1, at: location(user), extra: [("steps".to_string(), json!(1)), ("because".into(), json!(format!("imports {}", n.path())))].into_iter().collect() }); }
            }
        }
        let list = Report::ranking("Tests to run", "likelihood", items, cx.params.usize("limit"));
        Ok(if cx.nested { list } else { titled(cx, &r.c, list).note("Tests that reach the code in ways the index cannot see are missing, so run everything before a release.") })
    }
}

pub struct UntestedChanges;
impl Analysis for UntestedChanges {
    fn manifest(&self) -> Manifest { Manifest::new("untested-changes", "Which changed functions does no test reach?").of_change().param("limit", "rows", 200u64).part_of("review") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (c, g, limit) = (cx.change()?, cx.graph()?, cx.params.usize("limit"));
        let title = "Changed without a test";
        // Without any visible test the list would be everything.
        if !g.nodes().map(|n| n.1).any(|n| n.kind == NodeKind::Symbol && cx.tests.symbol(&n)) { return Ok(titled(cx, &c, Report::findings(title, vec![], limit).note("This project has no visible tests."))); }
        let seen = tested(cx.tests, &g, cx.limit(&DEPTH));
        let items = c.all.symbols.iter().filter(|s| matches!(s.change.as_str(), "added" | "modified" | "signature") && SymbolKind::parse(&s.kind).is_some_and(|k| k.is_callable())).filter_map(|s| {
            let i = g.idx(s.id?)?;
            let n = &g.at(i);
            (!seen[i] && !cx.tests.symbol(n)).then(|| Finding::new("untested-change", Severity::Note, location(n), format!("{} was {} and no test is seen to reach it", s.name, if s.change == "added" { "added" } else { "changed" }), format!("untested:{}", n.id)))
        });
        Ok(titled(cx, &c, Report::findings(title, items, limit).note("Reached means through calls the index can see, up to 6 steps; calls through interfaces, macros or HTTP are not seen.")))
    }
}

pub struct Untested;
impl Analysis for Untested {
    fn manifest(&self) -> Manifest { Manifest::new("untested", "Which complicated or widely used functions does no test reach?").param("path", "directory or glob", "").param("limit", "rows", 40u64) }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (g, ok) = (cx.graph()?, cx.scope()?);
        let mut seen: Vec<bool> = g.nodes().map(|n| n.1).map(|n| matches!(n.kind, NodeKind::Symbol | NodeKind::File) && cx.tests.symbol(&n)).collect();
        if !seen.contains(&true) { return Err(Error::not_found("tests in this project")); }
        let mut work: Vec<usize> = (0..seen.len()).filter(|i| seen[*i]).collect();
        while let Some(i) = work.pop() { for (e, j) in g.out(i) { if e.kind.is_use() && e.detail() != "import" && !seen[j] { seen[j] = true; work.push(j); } } }
        let (mut all, mut items) = (0usize, vec![]);
        for (i, n) in g.symbols().filter(|(_, n)| ok(n) && !cx.tests.symbol(n) && SymbolKind::parse(n.sub()).is_some_and(|k| k.is_callable())) {
            all += 1;
            if seen[i] { continue; }
            let users = g.inc(i).filter(|e| e.0.kind.is_use()).map(|e| e.1).collect::<BTreeSet<_>>().len();
            let x = metric(&n, "complexity").unwrap_or(1.0);
            items.push(rank(&n, (x * (2.0 + users as f64).log2() * 10.0).round() / 10.0, [("complexity", json!(x)), ("users", json!(users))]));
        }
        let missed = items.len();
        Ok(Report::ranking("Functions no test reaches", "score", items, cx.params.usize("limit")).note(format!("{} of {all} functions are reached by a test through visible calls. score = complexity × log2(2 + users).", all - missed)))
    }
}
