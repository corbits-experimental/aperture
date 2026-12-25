//! How the dependences between files differ between two versions.

use crate::dependence::{Links, Which, links};
use crate::past;
use aperture_model::*;
use aperture_module_api::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

type Pair = (String, String);
/// Files that depend on each other, by name. A file that was moved has its
/// present name in both versions.
#[derive(Default)]
pub struct Side { pub files: BTreeSet<String>, /// What each depends on, and where it says so.
    pub on: BTreeMap<String, BTreeMap<String, Location>> }
impl Side {
    fn new(l: Links, name: impl Fn(&str) -> String) -> Side {
        let mut on: BTreeMap<String, BTreeMap<String, Location>> = BTreeMap::new();
        for ((a, b), at) in l.at { on.entry(name(&l.nodes[a])).or_default().insert(name(&l.nodes[b]), at); }
        Side { files: l.nodes.iter().map(|n| name(n)).collect(), on }
    }
    /// All that a file depends on, through any number of others, as if one
    /// pair did not depend on each other.
    pub fn reach<'a>(&'a self, from: &'a str, without: Option<(&str, &str)>) -> BTreeSet<&'a str> {
        let (mut seen, mut next) = (BTreeSet::from([from]), vec![from]);
        while let Some(f) = next.pop() {
            for t in self.on.get(f).into_iter().flat_map(|m| m.keys()) { if without != Some((f, t)) && seen.insert(t) { next.push(t); } }
        }
        seen.remove(from);
        seen
    }
    /// Files that depend on this one, through any number of others.
    pub fn users(&self, of: &str) -> usize {
        let mut back: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (a, m) in &self.on { for b in m.keys() { back.entry(b).or_default().push(a); } }
        let (mut seen, mut next) = (BTreeSet::from([of]), vec![of]);
        while let Some(f) = next.pop() { for t in back.get(f).into_iter().flatten() { if seen.insert(t) { next.push(t); } } }
        seen.len() - 1
    }
}
pub struct Drift { pub before: Side, pub now: Side, pub came: BTreeMap<Pair, Location>, /// Where it was, by the name of then.
    pub went: BTreeMap<Pair, Location> }

/// For the change that the parameters name. Tests are left out.
pub fn drift(cx: &AnalysisContext) -> Result<Arc<Drift>> {
    cx.shared(&format!("drift {:?}", (cx.params.str("from"), cx.params.str("to"))), || {
        let c = cx.change()?;
        let (old, now) = past::both(cx, |cx| links(cx, Which { types: true, ..Default::default() }))?;
        let moved: BTreeMap<&str, &str> = c.all.files.iter().filter_map(|f| Some((f.old_path.as_deref()?, f.path.as_str()))).collect();
        let (before, now) = (Side::new(old, |p| moved.get(p).copied().unwrap_or(p).to_string()), Side::new(now, |p| p.to_string()));
        let only = |a: &Side, b: &Side| a.on.iter().flat_map(|(f, m)| m.iter().map(move |(t, at)| ((f.clone(), t.clone()), at.clone()))).filter(|((f, t), _)| !b.on.get(f).is_some_and(|m| m.contains_key(t))).collect();
        Ok(Drift { came: only(&now, &before), went: only(&before, &now), before, now })
    })
}
/// A file that depends on more of what was there before.
pub struct Grown { pub file: String, pub before: usize, pub now: usize, /// Without this alone it would not have grown.
    pub because: Option<(Pair, Location)>, /// Files that depend on it, and so on all this too.
    pub users: usize }
const CAUSES: Limit = Limit::new("growth_causes", 50, "New imports that are each tried as the one because of which a file depends on more than before.").within(0, 1_000_000);
pub(crate) const LIMIT: &Limit = &CAUSES;
/// Files with a new import that reach at least so many more, the most first.
pub fn grown(cx: &AnalysisContext, d: &Drift, least: usize, most: usize) -> (Vec<Grown>, usize) {
    // A file that was split reaches its parts; those are not more.
    let count = |v: BTreeSet<&str>| v.into_iter().filter(|f| d.before.files.contains(*f)).count();
    let from: BTreeSet<&str> = d.came.keys().map(|p| p.0.as_str()).filter(|f| d.before.files.contains(*f)).collect();
    let mut v: Vec<(&str, usize, usize)> = from.into_iter().map(|f| (f, d.before.reach(f, None).len(), count(d.now.reach(f, None)))).filter(|(_, a, b)| *b >= a + least.max(1)).collect();
    v.sort_by_key(|(f, a, b)| (std::cmp::Reverse(b - a), *f));
    let all = v.len();
    let out = v.into_iter().take(most).map(|(f, before, now)| {
        let near = d.now.reach(f, None);
        // Its own first, as those are the easiest to undo.
        let own = d.came.iter().filter(|(p, _)| p.0 == f);
        let far = d.came.iter().filter(|(p, _)| p.0 != f && near.contains(p.0.as_str()));
        let because = own.chain(far).take(cx.limit(&CAUSES)).find(|(p, _)| count(d.now.reach(f, Some((&p.0, &p.1)))) <= before).map(|(p, at)| (p.clone(), at.clone()));
        Grown { file: f.into(), before, now, because, users: d.now.users(f) }
    }).collect();
    (out, all)
}
