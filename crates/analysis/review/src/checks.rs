//! Checks that compare the change with what was there before. Checks that
//! only look at the present code live with their subject.

use aperture_core::copies::{ALIKE, Form, LEAST, closest, forms};
use aperture_model::*;
use aperture_module_api::*;
use aperture_store_api::ChangeKind;
use std::collections::BTreeSet;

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
    fn manifest(&self) -> Manifest { check("new-copies", "Which functions did this change add although much the same exists already?").param("least", "ignore smaller functions, in tokens", LEAST as u64) }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (c, g) = (cx.change()?, cx.graph()?);
        Ok(Report::findings("New copies of existing code", copies(cx, &g, &c, cx.params.usize("least")), cx.params.usize("limit")))
    }
}

/// Functions this change adds although much the same exists already.
fn copies(cx: &AnalysisContext, g: &CodeGraph, c: &Change, least: usize) -> Vec<Finding> {
    let t = cx.tests;
    let added: BTreeSet<NodeId> = c.all.symbols.iter().filter(|s| s.change == "added" && SymbolKind::parse(&s.kind).is_some_and(|k| k.is_callable())).filter_map(|s| s.id).collect();
    if !added.iter().any(|i| g.node(*i).is_some_and(|n| !t.symbol(&n))) { return vec![]; }
    let (new, old): (Vec<Form>, Vec<Form>) = forms(cx, g, least, |n| !t.symbol(n)).into_iter().partition(|f| added.contains(&f.node.id));
    let mut out: Vec<_> = new.iter().filter_map(|f| Some((f, closest(cx, f, &old, ALIKE)?))).collect();
    out.sort_by_key(|(f, _)| (f.node.path(), f.node.start));
    out.into_iter().map(|(f, (like, o))| {
        let (n, o) = (&f.node, &o.node);
        let how = if like == 1.0 { "exactly".to_string() } else { format!("about {:.0}%", like * 100.0) };
        Finding::new("duplicates-existing", Severity::Warning, location(n), format!("{} has the shape of {} at {}:{} ({how})", n.qname(), o.qname(), o.path(), o.line), format!("duplicate:{}", n.id))
    }).collect()
}
