//! What a change means: what depends on it, what it breaks, which tests reach
//! it, and which problems it brings. [`Review`] and [`Problems`] only put
//! parts together; every part is an analysis of its own.

mod api;
mod checks;
mod reach;
pub use api::ApiChanges;
pub use checks::{ComplexityGrew, MergeConflicts, NewCopies};
pub use reach::{AffectedTests, ChangeReach, ChangedSymbols, UnrunChanges, Untested, UntestedChanges};

use aperture_model::*;
use aperture_module_api::*;

/// Says which change a report is about, unless it stands under that title.
fn titled(cx: &AnalysisContext, c: &Change, r: Report) -> Report { if cx.nested { r } else { r.note(format!("For {}.", c.title)) } }

pub struct Review;
impl Analysis for Review {
    fn manifest(&self) -> Manifest {
        Manifest::new("review", "What should a reviewer know about this change: its risk, what it breaks and reaches, tests to run, and what it left out?").group("change").words("pull request,PR,diff,regression,what changed").of_change().param("commits", "history to compare with", 1000u64).param("only", "one part of it, or a part of a part, such as affected-tests or new-copies", "").param("limit", "rows of each part", 200u64).param("limit", "rows per section", 20u64)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let only = cx.params.str("only");
        if !only.is_empty() { return cx.part(only); }
        let c = cx.change()?;
        let title = format!("Review of {}", c.title);
        if c.all.files.is_empty() { return Ok(Report::new(title, Shape::Sections { sections: vec![] }).note("Nothing changed.")); }
        let sections = cx.parts(&[]).into_iter().map(|p| match p.failure() { Some(f) => Report::findings(&p.id, vec![f], 1), None => p.result.unwrap() }).collect();
        Ok(Report::new(title, Shape::Sections { sections }))
    }
}

/// What checks find on the lines this change wrote. A check may know nothing
/// of changes; one that does decides for itself what belongs to them.
pub struct Problems;
impl Analysis for Problems {
    fn manifest(&self) -> Manifest { Manifest::new("problems", "Which problems does this change bring?").group("change").words("lint,violations,regressions").of_change().param("limit", "rows", 200u64).part_of("review") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let c = cx.change()?;
        let (items, _) = cx.merged(&[("limit", 100_000.into())], &|m, f| m.takes_change() || c.touches(&f.at));
        Ok(titled(cx, &c, Report::findings("Problems on the changed lines", items, cx.params.usize("limit"))))
    }
}
