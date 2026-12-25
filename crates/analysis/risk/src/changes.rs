//! What can be measured about a change, as in just-in-time defect prediction
//! (Kamei et al.). The usual weights were chosen like those for files.

use aperture_model::*;
use aperture_module_api::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::BTreeSet;
use std::sync::Arc;

type Measure = fn(&[Candidate]) -> Vec<f64>;
struct Built { id: &'static str, about: &'static str, weight: Option<f64>, f: Measure }
impl ChangeSignal for Built {
    fn info(&self) -> SignalInfo { SignalInfo::new(self.id, self.about, self.weight) }
    fn measure(&self, _: &AnalysisContext, changes: &[Candidate]) -> Result<Vec<f64>> { Ok((self.f)(changes)) }
}
/// Those that come with Aperture.
pub fn all() -> Vec<Arc<dyn ChangeSignal>> {
    let s = |id, about, weight, f: Measure| Arc::new(Built { id, about, weight, f }) as Arc<dyn ChangeSignal>;
    vec![
        s("lines", "lines added and deleted; larger changes hide more", None, |c| each(c, |x| x.sizes.iter().map(|l| (l.added + l.deleted) as f64).sum())),
        s("files", "files; more places to get right at once", Some(0.0), |c| each(c, |x| x.sizes.len() as f64)),
        s("directories", "directories; touching several parts at once", None, |c| each(c, |x| x.sizes.iter().map(|l| l.path.rsplit_once('/').map_or("", |p| p.0)).collect::<BTreeSet<_>>().len() as f64)),
        s("spread", "0 if one file took all of it, higher if evenly spread", Some(1.0), |c| each(c, |x| {
            let total: f64 = x.sizes.iter().map(|l| (l.added + l.deleted) as f64).sum();
            x.sizes.iter().map(|l| (l.added + l.deleted) as f64 / total.max(1.0)).filter(|p| *p > 0.0).map(|p| -p * p.log2()).sum()
        })),
        s("earlier_changes", "earlier changes to these files, on average; busy files break more", None, |c| remembered(c, |n: &f64, _| *n, |n, _| *n += 1.0)),
        s("earlier_fixes", "earlier fixes to these files, on average; where bugs were, more follow", Some(1.0), |c| remembered(c, |n: &f64, _| *n, |n, c| *n += c.fix as u8 as f64)),
        s("added_lines", "lines added; new code brings new bugs", Some(2.0), |c| each(c, |x| x.sizes.iter().map(|l| l.added as f64).sum())),
        s("earlier_authors", "people who changed these files before, on average", None, |c| remembered(c, |s: &FxHashSet<String>, _| s.len() as f64, |s, c| if let Some(m) = c.commit { s.insert(m.author.clone()); })),
        s("recency", "how lately these files changed: 1 is just now, near 0 long ago", None, |c| {
            let now = |c: &Candidate| c.commit.map(|c| c.time);
            // Uncommitted work is newer than everything.
            let last = c.iter().filter_map(now).max().unwrap_or(0);
            remembered(c, |t: &i64, c| 1.0 / (1.0 + (now(c).unwrap_or(last) - t).max(0) as f64 / 86_400.0), move |t, c| *t = now(c).unwrap_or(last))
        }),
        s("new_author", "how little its author did here before: 1 is a first commit", None, |c| {
            let mut n: FxHashMap<&str, f64> = FxHashMap::default();
            c.iter().map(|x| x.commit.map_or(f64::NAN, |m| { let k = n.entry(m.author.as_str()).or_default(); *k += 1.0; 1.0 / *k })).collect()
        }),
    ]
}
fn each(c: &[Candidate], f: impl Fn(&Candidate) -> f64) -> Vec<f64> { c.iter().map(f).collect() }
