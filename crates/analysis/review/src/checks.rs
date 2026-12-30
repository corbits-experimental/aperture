//! Checks that compare the change with what was there before. Checks that
//! only look at the present code live with their subject.

use aperture_core::copies::{ALIKE, Form, LEAST, closest, forms, passages, texts};
use aperture_model::*;
use aperture_module_api::*;
use aperture_store_api::ChangeKind;
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::{BTreeMap, BTreeSet};

fn check(id: &str, q: &str) -> Manifest { Manifest::new(id, q).group("change").of_change().param("limit", "rows", 200u64).part_of("problems") }

pub struct ComplexityGrew;
impl Analysis for ComplexityGrew {
    fn manifest(&self) -> Manifest { check("complexity-grew", "Which functions did this change make hard to follow?").param("above", "complexity up to this is fine", 15u64).param("growth", "ignore smaller growth", 5u64) }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (c, g) = (cx.change()?, cx.graph()?);
        let (above, growth) = (cx.params.usize("above") as u32, cx.params.usize("growth") as u32);
        let items = c.all.symbols.iter().filter(|s| matches!(s.change.as_str(), "added" | "modified" | "signature")).filter_map(|s| {
            let n = s.id.and_then(|i| g.node(i))?;
            let (a, b) = s.complexity;
            (b > above && b >= a + growth && !cx.tests.symbol(&n)).then(|| Finding::new("complexity-grew", Severity::Warning, location(&n), if s.change == "added" { format!("{} is new and has complexity {b}", s.name) } else { format!("{} went from complexity {a} to {b}", s.name) }, format!("complexity:{}", n.id)))
        });
        Ok(Report::findings("Functions that grew complex", items, cx.params.usize("limit")))
    }
}

pub struct MergeConflicts;
impl Analysis for MergeConflicts {
    fn manifest(&self) -> Manifest { check("merge-conflicts", "Did this change leave a merge conflict unresolved?") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let change = cx.change()?;
        let items = change.all.files.iter().filter(|f| f.kind != ChangeKind::Deleted).filter_map(|f| {
            let s = cx.files.source(&f.path)?;
            let line = s.lines().position(|l| l.starts_with("<<<<<<< ")).filter(|_| s.contains("\n>>>>>>> "))? as u32 + 1;
            Some(Finding::new("merge-conflict", Severity::Error, Location::of(&f.path, line), "a merge conflict is not resolved", format!("conflict:{}", f.path)))
        });
        Ok(Report::findings("Unresolved merge conflicts", items, cx.params.usize("limit")))
    }
}

pub struct NewCopies;
impl Analysis for NewCopies {
    fn manifest(&self) -> Manifest { check("new-copies", "Which functions, or parts of functions, did this change add although much the same exists already?").param("least", "ignore smaller functions, in tokens", LEAST as u64).param("passage", "ignore less that is the same inside a function, in tokens", 40u64) }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (c, g) = (cx.change()?, cx.graph()?);
        Ok(Report::findings("New copies of existing code", copies(cx, &g, &c, cx.params.usize("least"), cx.params.usize("passage")), cx.params.usize("limit")))
    }
}

/// Functions this change adds although much the same exists already, and what
/// it repeats inside others.
fn copies(cx: &AnalysisContext, g: &CodeGraph, c: &Change, least: usize, passage: usize) -> Vec<Finding> {
    let mut whole = copied_functions(cx, g, c, least);
    let told: FxHashSet<NodeId> = whole.iter().filter_map(|f| f.at.id).collect();
    whole.extend(copied_parts(cx, g, c, passage, &told));
    whole
}
/// A small edit ends a run, so shorter ones count together if they stand in
/// the same two functions.
const RUN: usize = 25;
/// Lines that a file must share with the change to be read for it.
const SHARED: usize = 3;
fn copied_parts(cx: &AnalysisContext, g: &CodeGraph, c: &Change, least: usize, told: &FxHashSet<NodeId>) -> Vec<Finding> {
    let telling = |l: &str| { let l = l.trim(); (l.chars().filter(|c| c.is_alphanumeric()).count() >= 8).then(|| stable_hash(l.as_bytes())) };
    let files: Vec<Node<'_>> = g.files().map(|x| x.1).filter(|f| !f.lang().is_empty() && !is_generated(f) && !cx.tests.file(f.path())).collect();
    let new: FxHashSet<u64> = files.iter().filter_map(|f| Some((f, c.lines.get(f.path())?))).flat_map(|(f, l)| {
        let src = cx.files.source(f.path()).unwrap_or_default();
        let lines: Vec<&str> = src.lines().collect();
        l.iter().flat_map(|(a, b)| lines.get((*a as usize).saturating_sub(1)..(*b as usize).min(lines.len())).unwrap_or_default()).filter_map(|l| telling(l)).collect::<Vec<_>>()
    }).collect();
    if new.len() < SHARED { return vec![]; }
    let mut files: Vec<Node<'_>> = files.into_par_iter().filter(|f| c.lines.contains_key(f.path()) || cx.files.source(f.path()).is_some_and(|s| s.lines().filter_map(telling).filter(|h| new.contains(h)).collect::<FxHashSet<_>>().len() >= SHARED)).collect();
    files.sort_by(|a, b| a.path().cmp(b.path()));
    let (spans, tokens) = texts(cx, &files, true);
    let mut within: FxHashMap<&str, Vec<Node<'_>>> = FxHashMap::default();
    for (_, s) in g.symbols().filter(|(_, s)| s.sub() != "impl") { within.entry(s.path()).or_default().push(s); }
    #[derive(Clone)]
    struct Part { path: String, id: Option<NodeId>, name: String, lines: (u32, u32), new: bool }
    let part = |(f, a, b): (u32, u32, u32)| {
        let (path, s) = (files[f as usize].path(), &spans[f as usize]);
        let (start, end) = (s[a as usize].start, s[b as usize - 1].end);
        let facts = cx.files.facts(path)?;
        let lines = (facts.line_of(start), facts.line_of(end.max(1) - 1));
        // Where most of it stands: a run may begin with the end of another.
        let half = s[(a + b) as usize / 2].start;
        let of = within.get(path).and_then(|v| v.iter().filter(|n| n.start <= half && half < n.end).min_by_key(|n| n.end - n.start));
        let written = c.lines.get(path).map_or(0, |v| (lines.0..=lines.1).filter(|l| v.iter().any(|(a, b)| (*a..=*b).contains(l))).count());
        Some(Part { path: path.into(), id: of.map(|n| n.id), name: of.map_or_else(|| path.to_string(), |n| n.qname().to_string()), lines, new: written * 5 >= (lines.1 - lines.0 + 1) as usize * 4 })
    };
    type Both = (String, String, String, String);
    let mut all: BTreeMap<Both, (usize, Part, Part)> = BTreeMap::new();
    for group in passages(cx, &tokens, RUN) {
        let size = (group[0].2 - group[0].1) as usize;
        let mut parts: Vec<Part> = group.iter().filter_map(|r| part(*r)).collect();
        // What was there already comes first, and all others repeat it.
        parts.sort_by_key(|p| p.new);
        let mut parts = parts.into_iter();
        let Some(first) = parts.next() else { continue };
        for p in parts.filter(|p| p.new && p.id.is_none_or(|i| !told.contains(&i))) {
            let key = (p.path.clone(), p.name.clone(), first.path.clone(), first.name.clone());
            let e = all.entry(key).or_insert_with(|| (0, p, first.clone()));
            e.0 += size;
        }
    }
    // One new function is reported once, with the one that it repeats most.
    let mut most: BTreeMap<(String, String), (usize, Part, Part)> = BTreeMap::new();
    for (k, v) in all.into_iter().filter(|x| x.1.0 >= least) { let e = most.entry((k.0, k.1)); match e { std::collections::btree_map::Entry::Occupied(mut o) => if v.0 > o.get().0 { o.insert(v); }, std::collections::btree_map::Entry::Vacant(e) => { e.insert(v); } } }
    most.into_values().map(|(size, p, o)| {
        let at = Location { id: p.id, path: p.path.clone(), line: p.lines.0 };
        let of = if p.path == o.path && p.name == o.name { "itself" } else { &o.name };
        Finding::new("repeats-existing", Severity::Warning, at, format!("{} repeats a part of {} at {}:{} ({size} tokens the same, from here on)", p.name, of, o.path, o.lines.0), format!("repeats:{}:{}:{}:{}", p.path, p.name, o.path, o.name))
    }).collect()
}
/// Functions this change adds although much the same exists already.
fn copied_functions(cx: &AnalysisContext, g: &CodeGraph, c: &Change, least: usize) -> Vec<Finding> {
    let t = cx.tests;
    let added: BTreeSet<NodeId> = c.all.symbols.iter().filter(|s| s.change == "added" && SymbolKind::parse(&s.kind).is_some_and(|k| k.is_callable())).filter_map(|s| s.id).collect();
    if !added.iter().any(|i| g.node(*i).is_some_and(|n| !t.symbol(&n))) { return vec![]; }
    let generated: FxHashSet<&str> = g.files().filter(|(_, f)| is_generated(f)).map(|(_, f)| f.path()).collect();
    let (new, old): (Vec<Form>, Vec<Form>) = forms(cx, g, least, |n| !t.symbol(n)).into_iter().filter(|f| !generated.contains(f.node.path())).partition(|f| added.contains(&f.node.id));
    let mut out: Vec<_> = new.iter().filter_map(|f| Some((f, closest(cx, f, &old, ALIKE)?))).collect();
    out.sort_by_key(|(f, _)| (f.node.path(), f.node.start));
    out.into_iter().map(|(f, (like, o))| {
        let (n, o) = (&f.node, &o.node);
        let how = if like == 1.0 { "exactly".to_string() } else { format!("about {:.0}%", like * 100.0) };
        Finding::new("duplicates-existing", Severity::Warning, location(n), format!("{} has the shape of {} at {}:{} ({how})", n.qname(), o.qname(), o.path(), o.line), format!("duplicate:{}", n.id))
    }).collect()
}
