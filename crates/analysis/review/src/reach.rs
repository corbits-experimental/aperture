//! How far a change goes: symbols, files and tests that depend on it.

use crate::titled;
use aperture_model::*;
use aperture_module_api::*;
use aperture_core::Abilities;
use aperture_core::coverage::{Ran, crap};
use aperture_core::reach::{DEPTH, dependents, tested, users_of};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The change and all that depends on it, computed once per request.
struct Reach { g: Arc<CodeGraph>, c: Arc<Change>, users: BTreeMap<usize, (u32, f64)>, paths: BTreeSet<String> }
fn reach(cx: &AnalysisContext) -> Result<Arc<Reach>> {
    cx.shared(&format!("reach {:?}", (cx.params.str("from"), cx.params.str("to"))), || {
        let (g, c) = (cx.graph()?, cx.change()?);
        // Moving code changes no behaviour, though it may break imports.
        let start: Vec<usize> = c.all.symbols.iter().filter(|s| s.change != "moved").filter_map(|s| g.idx(s.id?)).collect();
        Ok(Reach { users: users_of(&cx.uses()?, &start, cx.limit(&DEPTH) as u32), paths: c.all.files.iter().flat_map(|f| [Some(f.path.clone()), f.old_path.clone()]).flatten().collect(), g, c })
    })
}

pub struct ChangedSymbols;
impl Analysis for ChangedSymbols {
    fn manifest(&self) -> Manifest { Manifest::new("changed-symbols", "Which functions and types did this change touch, and how much depends on each?").group("change").words("diff,moved,renamed,touched").of_change().param("limit", "rows", 200u64).part_of("review") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (c, g, limit) = (cx.change()?, cx.graph()?, cx.params.usize("limit"));
        let at: Vec<Option<usize>> = c.all.symbols.iter().map(|s| s.id.and_then(|i| g.idx(i))).collect();
        let mut sym: Vec<(usize, Vec<Value>)> = c.all.symbols.iter().zip(dependents(&cx.uses()?, &at, cx.limit(&DEPTH))).map(|(s, all)| {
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
    fn manifest(&self) -> Manifest { Manifest::new("change-reach", "Which other files depend on what this change touches?").group("change").words("blast radius,downstream").of_change().param("limit", "rows", 200u64).part_of("review") }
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
    fn manifest(&self) -> Manifest { Manifest::new("affected-tests", "Which tests should run for this change?").group("change").words("which tests to run,test selection").of_change().param("limit", "rows", 200u64).part_of("review") }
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
            if !n.lang().is_empty() && t.file(n.path()) && !best.contains_key(n.path()) { best.insert(n.path(), (1.0, 0, i)); items.push(RankItem { label: n.path().to_string(), value: 1.0, at: location(&n), extra: [("steps".to_string(), json!(0)), ("because".into(), json!("it changed"))].into_iter().collect() }); }
            for (_, j) in g.inc(i).filter(|e| e.0.kind == EdgeKind::Imports) {
                let user = &g.at(j);
                if t.file(user.path()) && !best.contains_key(user.path()) { best.insert(user.path(), (0.1, 1, j)); items.push(RankItem { label: user.path().to_string(), value: 0.1, at: location(user), extra: [("steps".to_string(), json!(1)), ("because".into(), json!(format!("imports {}", n.path())))].into_iter().collect() }); }
            }
        }
        let list = Report::ranking("Tests to run", "likelihood", items, cx.params.usize("limit"));
        Ok(if cx.nested { list } else { titled(cx, &r.c, list).note("Tests that reach the code in ways the index cannot see are missing, so run everything before a release.") })
    }
}

/// Tests need no function of their own: `test("…", () => …)` is code of a file.
fn any_test(cx: &AnalysisContext, g: &CodeGraph) -> bool { g.nodes().any(|(_, n)| matches!(n.kind, NodeKind::Symbol | NodeKind::File) && cx.tests.symbol(&n)) }

pub struct UntestedChanges;
impl Analysis for UntestedChanges {
    fn manifest(&self) -> Manifest { Manifest::new("untested-changes", "Which changed functions does no test reach?").group("change").words("coverage gap,missing tests").of_change().param("limit", "rows", 200u64).part_of("review") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (c, g, limit) = (cx.change()?, cx.graph()?, cx.params.usize("limit"));
        let title = "Changed without a test";
        // Without any visible test the list would be everything.
        if !any_test(cx, &g) { return Ok(titled(cx, &c, Report::findings(title, vec![], limit).note("This project has no visible tests."))); }
        let seen = tested(cx.tests, &cx.uses()?);
        let items = c.all.symbols.iter().filter(|s| matches!(s.change.as_str(), "added" | "modified" | "signature") && SymbolKind::parse(&s.kind).is_some_and(|k| k.is_callable())).filter_map(|s| {
            let i = g.idx(s.id?)?;
            let n = &g.at(i);
            (!seen[i] && !cx.tests.symbol(n)).then(|| Finding::new("untested-change", Severity::Note, location(n), format!("{} was {} and no test is seen to reach it", s.name, if s.change == "added" { "added" } else { "changed" }), format!("untested:{}", n.id)))
        });
        let r = Report::findings(title, items, limit);
        Ok(titled(cx, &c, if r.shape.is_empty() { r } else { r.note("Reached means through any number of uses the index can see; calls through interfaces count for every implementation; calls through macros or HTTP are not seen.") }))
    }
}

pub struct Untested;
impl Analysis for Untested {
    fn manifest(&self) -> Manifest {
        let mut m = Manifest::new("untested", "Which functions are the riskiest to change because tests do not run them?").group("quality").words("coverage,lcov,CRAP,missing tests").param("path", "directory or glob", "").param("limit", "rows", 40u64);
        m.details = "With `coverage = [\"coverage/lcov.info\"]` in aperture.toml it ranks by CRAP, complexity² × (1 − coverage)³ + complexity, from the lines that ran; above 30 is commonly called risky. Without it, it lists functions that no test is seen to reach through calls, by complexity × log2(2 + users).".into();
        m
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (g, ok) = (cx.graph()?, cx.scope()?);
        let ours: Vec<(usize, Node<'_>)> = g.symbols().filter(|(_, n)| ok(n) && !cx.tests.symbol(n) && SymbolKind::parse(n.sub()).is_some_and(|k| k.is_callable())).collect();
        let complexity = |n: &Node<'_>| metric(n, "complexity").unwrap_or(1.0);
        let mut notes = vec![];
        if !cx.config.coverage.is_empty() {
            let c = cx.coverage()?;
            let known: Vec<(&Node<'_>, Ran)> = ours.iter().filter_map(|(_, n)| Some((n, c.node(n)?))).collect();
            notes = c.notes();
            if !known.is_empty() {
                let items = known.iter().filter(|(_, r)| r.ran < r.lines).map(|(n, r)| rank(n, (crap(complexity(n), r.share()) * 10.0).round() / 10.0, [("coverage", json!(format!("{}%", r.percent()))), ("complexity", json!(complexity(n))), ("lines not run", json!(r.missing()))]));
                let mut r = Report::ranking("Functions that tests leave out", "CRAP", items, cx.params.usize("limit")).note("CRAP = complexity² × (1 − coverage)³ + complexity.");
                if known.len() < ours.len() { r = r.note(format!("Unknown for {} of {} functions, which are not in this list.", ours.len() - known.len(), ours.len())); }
                return Ok(notes.into_iter().fold(r, Report::note));
            }
            notes.push("Nothing here was measured, so this goes by the calls that can be seen.".into());
        }
        if !any_test(cx, &g) { return Err(Error::not_found("tests in this project")); }
        let seen = tested(cx.tests, &cx.uses()?);
        let items: Vec<RankItem> = ours.iter().filter(|(i, _)| !seen[*i]).map(|(i, n)| {
            let users = g.inc(*i).filter(|e| e.0.kind.is_use()).map(|e| e.1).collect::<BTreeSet<_>>().len();
            rank(n, (complexity(n) * (2.0 + users as f64).log2() * 10.0).round() / 10.0, [("complexity", json!(complexity(n))), ("users", json!(users))])
        }).collect();
        let reached = ours.len() - items.len();
        let r = Report::ranking("Functions no test reaches", "score", items, cx.params.usize("limit")).note(format!("{reached} of {} functions are reached by a test through visible calls, dynamic dispatch included. score = complexity × log2(2 + users).", ours.len()));
        Ok(notes.into_iter().fold(r, Report::note))
    }
}

/// Lines that the change wrote and that no test ran.
pub struct UnrunChanges;
impl Analysis for UnrunChanges {
    fn applies(&self, c: &toml_value::Config) -> bool { !c.coverage.is_empty() }
    fn manifest(&self) -> Manifest { Manifest::new("unrun-changes", "Which changed lines did not run in the tests?").group("change").words("patch coverage,diff coverage,lcov").of_change().param("limit", "rows", 200u64).part_of("review") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (c, cov, g) = (cx.change()?, cx.coverage()?, cx.graph()?);
        let (mut all, mut ran, mut items, mut unknown) = (0, 0, vec![], BTreeSet::new());
        for f in c.all.files.iter().filter(|f| cx.files.language(&f.path).is_some() && !cx.tests.file(&f.path)) {
            let Some(lines) = c.lines.get(&f.path) else { continue };
            // The report speaks of the files as they are, not of another version.
            let same = c.to.is_none() || f.new_blob.is_some() && cx.files.source(&f.path).map(|s| BlobId::of(s.as_bytes())) == f.new_blob;
            if !same || cov.of(&f.path, 0, u32::MAX).is_none() { unknown.insert(f.path.as_str()); continue; }
            for r in lines.iter().filter_map(|(a, b)| cov.of(&f.path, *a, *b)) {
                (all, ran) = (all + r.lines, ran + r.ran);
                for (a, b) in r.missed {
                    let inside = g.in_file(&f.path).filter(|(_, n)| n.kind == NodeKind::Symbol && n.line <= a && b <= n.end_line).min_by_key(|(_, n)| n.end_line - n.line).map(|(_, n)| n);
                    let what = if a == b { format!("line {a}") } else { format!("lines {a}–{b}") };
                    let of = inside.as_ref().map_or(String::new(), |n| format!(" of {}", n.qname()));
                    items.push(Finding::new("line-not-run", Severity::Note, Location { id: inside.map(|n| n.id), path: f.path.clone(), line: a }, format!("{what}{of} did not run in any test"), format!("{:016x}", stable_hash_parts(&["unrun", &f.path, &of, &(b - a).to_string()]))));
                }
            }
        }
        let mut r = Report::findings("Changed lines that did not run", items, cx.params.usize("limit"));
        if all > 0 { r = r.note(format!("{ran} of {all} changed lines that can run did, {}%.", ran * 100 / all)); }
        if let Some(f) = unknown.first() { r = r.note(format!("Unknown for {} changed files, such as {f}: they changed after they were measured, or no report names them.", unknown.len())); }
        r.notes.extend(cov.notes().into_iter().filter(|n| n.starts_with("No coverage report")));
        Ok(titled(cx, &c, r))
    }
}
