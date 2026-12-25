//! Checks that compare the change with what was there before. Checks that
//! only look at the present code live with their subject.

use aperture_model::*;
use aperture_module_api::*;
use aperture_store_api::ChangeKind;
use rayon::prelude::*;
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
    fn manifest(&self) -> Manifest { check("new-copies", "Which functions did this change add although much the same exists already?").param("least", "ignore smaller functions, in syntax nodes", 50u64) }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (c, g) = (cx.change()?, cx.graph()?);
        Ok(Report::findings("New copies of existing code", copies(cx, &g, &c, cx.params.usize("least") as u32), cx.params.usize("limit")))
    }
}

/// Functions this change adds although much the same exists already.
fn copies(cx: &AnalysisContext, g: &CodeGraph, c: &Change, least: u32) -> Vec<Finding> {
    let t = cx.tests;
    let added: BTreeSet<NodeId> = c.all.symbols.iter().filter(|s| s.change == "added" && SymbolKind::parse(&s.kind).is_some_and(|k| k.is_callable())).filter_map(|s| s.id).collect();
    let paths: BTreeSet<&str> = added.iter().filter_map(|i| g.node(*i)).filter(|n| !t.symbol(n)).map(|n| n.path()).collect();
    if paths.is_empty() { return vec![]; }
    let prints = |p: &str| -> Vec<(Node<'_>, Vec<u32>, u64, u32)> {
        let Some(f) = cx.files.facts(p) else { return vec![] };
        g.in_file(p).map(|n| n.1).filter(|n| n.kind == NodeKind::Symbol && SymbolKind::parse(n.sub()).is_some_and(|k| k.is_callable()) && !t.symbol(n))
            .filter_map(|n| { let d = f.defs.iter().find(|d| d.name_span.start == n.name_start() && d.name == n.name())?; (d.nodes >= least && !d.fingerprint.is_empty()).then(|| (n, d.fingerprint.clone(), d.shape_hash, d.nodes)) }).collect()
    };
    let new: Vec<_> = paths.iter().flat_map(|p| prints(p)).filter(|n| added.contains(&n.0.id)).collect();
    if new.is_empty() { return vec![]; }
    let langs: BTreeSet<&str> = new.iter().map(|n| n.0.lang()).collect();
    let mut files: Vec<&str> = g.files().filter(|(_, n)| langs.contains(n.lang()) && !t.file(n.path())).map(|x| x.1.path()).collect();
    files.sort_unstable();
    let old: Vec<_> = files.par_iter().flat_map_iter(|p| prints(p)).filter(|n| !added.contains(&n.0.id)).collect();
    new.iter().filter_map(|(n, fp, shape, size)| {
        let (like, o) = old.par_iter().filter(|o| o.0.lang() == n.lang() && o.3 <= size * 2 && *size <= o.3 * 2).map(|o| (if o.2 == *shape { fp.len() + 1 } else { fp.iter().zip(&o.1).filter(|(a, b)| a == b).count() }, o)).max_by(|a, b| a.0.cmp(&b.0).then_with(|| (&b.1.0.path(), b.1.0.start).cmp(&(&a.1.0.path(), a.1.0.start))))?;
        if (like as f64) < fp.len() as f64 * 0.85 { return None; }
        let how = if like > fp.len() { "exactly".to_string() } else { format!("about {:.0}%", like as f64 * 100.0 / fp.len() as f64) };
        Some(Finding::new("duplicates-existing", Severity::Warning, location(n), format!("{} has the shape of {} at {}:{} ({how})", n.qname(), o.0.qname(), o.0.path(), o.0.line), format!("duplicate:{}", n.id)))
    }).collect()
}
