//! What can be measured about a file.
//!
//! Relative churn (Nagappan and Ball), authors with little part in a file
//! (Bird et al.), earlier fixes, complexity and position in the graph.
//!
//! The usual weights are those that found most of the files which needed fixes
//! later, over 30 periods of 9 projects, each judged by weights chosen without
//! it; see "Evidence" in docs/architecture.md.

use aperture_model::*;
use aperture_core::{Abilities};
use aperture_module_api::*;
use aperture_store_api::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

type Measure = fn(&AnalysisContext, &Past, &[FileSubject]) -> Result<Vec<f64>>;
struct Built { id: &'static str, about: &'static str, weight: Option<f64>, f: Measure }
impl FileSignal for Built {
    fn info(&self) -> SignalInfo { SignalInfo::new(self.id, self.about, self.weight) }
    fn measure(&self, cx: &AnalysisContext, past: &Past, files: &[FileSubject]) -> Result<Vec<f64>> { (self.f)(cx, past, files) }
}
/// Those that come with Aperture.
pub fn all() -> Vec<Arc<dyn FileSignal>> {
    let s = |id, about, weight, f: Measure| Arc::new(Built { id, about, weight, f }) as Arc<dyn FileSignal>;
    vec![
        s("changes", "commits that changed it", Some(0.0), |_, _, f| each(f, |x| x.touches.len() as f64)),
        s("complexity", "decision points of all its functions", Some(0.0), complexity),
        s("relative_churn", "lines changed after it was written ÷ its size", Some(0.0), relative_churn),
        s("authors", "people who changed it", Some(0.0), |_, p, f| each(f, |x| by_author(p, x).len() as f64)),
        s("minor_authors", "people who made under 5% of its changes", Some(0.0), |_, p, f| each(f, |x| { let n = x.touches.len() as f64; by_author(p, x).values().filter(|c| (**c as f64) < n * 0.05).count() as f64 })),
        s("fixes", "changes that say they fix something", Some(0.0), |_, p, f| each(f, |x| x.touches.iter().filter(|t| p.fix[t.0]).count() as f64)),
        s("lines", "its size", Some(1.0), |_, _, f| each(f, |x| x.node.end_line as f64)),
        s("recent_changes", "changes, each counting half as much per 90 days of age", Some(2.0), |_, p, f| { let now = p.log.first().map_or(0, |c| c.commit.time); each(f, |x| x.touches.iter().map(|t| 0.5f64.powf((now - p.log[t.0].commit.time).max(0) as f64 / (90.0 * 86_400.0))).sum()) }),
        s("change_partners", "other files in the same commits, on average", None, |_, p, f| each(f, |x| x.touches.iter().map(|t| p.log[t.0].changes.len() as f64 - 1.0).sum::<f64>() / x.touches.len().max(1) as f64)),
        s("used_by", "files that use it", None, |cx, _, f| links(cx, f, true)),
        s("uses", "files that it uses", None, |cx, _, f| links(cx, f, false)),
    ]
}
fn each(files: &[FileSubject], f: impl Fn(&FileSubject) -> f64) -> Result<Vec<f64>> { Ok(files.iter().map(f).collect()) }
fn by_author<'a>(p: &'a Past, x: &FileSubject) -> BTreeMap<&'a str, u32> {
    let mut m = BTreeMap::new();
    for t in &x.touches { *m.entry(p.log[t.0].commit.author.as_str()).or_default() += 1; }
    m
}
fn complexity(cx: &AnalysisContext, _: &Past, files: &[FileSubject]) -> Result<Vec<f64>> {
    let g = cx.graph()?;
    let mut sum: BTreeMap<&str, f64> = BTreeMap::new();
    for (_, n) in g.symbols() { if let Some(c) = metric(&n, "complexity") { *sum.entry(n.path()).or_default() += c; } }
    each(files, |x| sum.get(x.node.path()).copied().unwrap_or(0.0))
}
fn relative_churn(cx: &AnalysisContext, past: &Past, files: &[FileSubject]) -> Result<Vec<f64>> {
    let sizes = cx.sizes(past)?;
    each(files, |x| {
        // Writing a file is not churn; changing it is.
        let moved: u32 = x.touches.iter().filter(|t| t.1.kind != ChangeKind::Added).filter_map(|t| sizes.get(t.0)?.iter().find(|l| l.path == t.1.path)).map(|l| l.added + l.deleted).sum();
        moved as f64 / x.node.end_line.max(1) as f64
    })
}
fn links(cx: &AnalysisContext, files: &[FileSubject], incoming: bool) -> Result<Vec<f64>> {
    let g = cx.graph()?;
    let mut m: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for &(a, b, _) in cx.file_links()?.iter() { let (k, v) = if incoming { (b, a) } else { (a, b) }; m.entry(k).or_default().insert(v); }
    each(files, |x| g.idx(x.node.id).and_then(|i| m.get(&i)).map_or(0.0, |s| s.len() as f64))
}
