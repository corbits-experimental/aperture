//! What a rewritten function no longer does: wait for a call, catch its error,
//! clean up on every way out, check before it acts.
//!
//! Functions of both versions are paired, then the calls in them, and what
//! becomes of each call ([`aperture_flow::fates`]) is compared. A call that
//! moved into a function that the change added is looked up there.

mod calls;

use aperture_core::pairs::{At, Pairs, Text, pairs};
use aperture_flow::{Fate, Fates, Sure, Taken, fates};
use aperture_model::*;
use aperture_module_api::*;
use calls::{Call, Moved, matched};
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use std::collections::{BTreeMap, BTreeSet};

pub struct LostBehaviour;
/// Of the calls of the old function, how many must be found again for the
/// rest to be judged.
const KEPT: f64 = 0.34;

type Known = BTreeMap<String, Fates>;
struct Run<'a> { p: &'a Pairs, old: Known, new: Known, /// Names of functions that changed, from old to new.
    names: FxHashMap<String, String>, /// Added functions by name.
    added: FxHashMap<&'a str, Vec<&'a At>>, /// Functions that need no waiting any more.
    prompt: BTreeSet<String> }

fn known(cx: &AnalysisContext, m: &BTreeMap<String, std::sync::Arc<Text>>) -> Known {
    m.par_iter().filter_map(|(p, t)| Some((p.clone(), fates(&t.src, &t.tree, cx.files.vocabulary(p)?)))).collect()
}
fn last(q: &str) -> &str { q.rsplit('.').next().unwrap_or(q) }

impl<'a> Run<'a> {
    fn calls(&self, at: &'a At, old: bool) -> Vec<Call<'a>> where Self: 'a {
        let (t, i) = (&at.0, at.1);
        let d = t.def(i);
        let Some(f) = (if old { &self.old } else { &self.new }).get(&t.path) else { return vec![] };
        // Those of a function inside it are its own.
        let inner: Vec<Span> = t.facts.defs.iter().filter(|x| x.kind.is_callable() && x.span != d.span && d.span.contains(&x.span)).map(|x| x.span).collect();
        f.calls.iter().filter(|c| d.span.contains(&c.call) && !inner.iter().any(|s| s.contains(&c.call))).map(|c| Call::new(t, *c, |n| if old { self.names.get(n).map(|s| s.as_str()) } else { None })).collect()
    }
    /// Where the calls went that are not in the function itself: into those
    /// that it calls and that are new.
    fn helpers(&self, calls: &[Call<'a>]) -> Vec<Moved<'a>> where Self: 'a {
        let mut out: Vec<Moved<'a>> = vec![];
        let mut seen: BTreeSet<(String, u32)> = BTreeSet::new();
        let mut next: Vec<Moved<'a>> = calls.iter().map(|c| Moved { call: c.clone(), through: vec![] }).collect();
        for _ in 0..4 {
            let mut more = vec![];
            for m in &next {
                for at in self.added.get(&*m.call.name).into_iter().flatten() {
                    if !seen.insert((at.0.path.clone(), at.1)) { continue; }
                    let through: Vec<Fate> = m.through.iter().copied().chain([m.call.fate]).collect();
                    more.extend(self.calls_of(at).into_iter().map(|call| Moved { call, through: through.clone() }));
                }
            }
            if more.is_empty() { break; }
            out.extend(more.iter().cloned());
            next = more;
        }
        out
    }
    fn calls_of(&self, at: &'a At) -> Vec<Call<'a>> where Self: 'a { self.calls(at, false) }
}

impl Analysis for LostBehaviour {
    fn manifest(&self) -> Manifest {
        Manifest::new("lost-behaviour", "What did a rewritten function stop doing: awaiting a call, catching its error, cleaning up on every way out, checking first?").group("change").words("regression,refactor,dropped await,missing await,unhandled error,swallowed,cleanup,equivalence").of_change().param("limit", "rows", 200u64).part_of("problems")
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (c, p) = (cx.change()?, pairs(cx)?);
        let mut r = Run { p: &p, old: known(cx, &p.before), new: known(cx, &p.after), names: Default::default(), added: Default::default(), prompt: Default::default() };
        for s in &c.all.symbols {
            if let Some(o) = &s.old_name && last(o) != last(&s.name) { r.names.insert(last(o).into(), last(&s.name).into()); }
            let waits = |t: &str| t.split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "async" | "Promise" | "PromiseLike" | "Awaitable" | "Future"));
            if waits(&s.before) && !s.after.is_empty() && !waits(&s.after) { r.prompt.insert(last(&s.name).into()); }
        }
        for a in &p.added { r.added.entry(&a.0.def(a.1).name).or_default().push(a); }
        let r = &r;
        let judged: Vec<(Vec<Finding>, Option<bool>)> = p.changed.par_iter().map(|x| {
            let (old, new) = (r.calls(&x.old, true), r.calls(&x.new, false));
            if old.is_empty() { return (vec![], None); }
            let there = r.helpers(&new);
            let found = matched(&old, &new, &there);
            if (found.iter().flatten().count() as f64) < old.len() as f64 * KEPT { return (vec![], Some(false)); }
            (compare(r, &x.old, &x.new, (&old, &new), &there, &found), Some(true))
        }).collect();
        let count = |b: bool| judged.iter().filter(|x| x.1 == Some(b)).count();
        // Functions that called nothing have nothing to lose here.
        let (all, not) = (count(true), count(false));
        let report = Report::findings("Behaviour that a rewrite lost", judged.into_iter().flat_map(|x| x.0), cx.params.usize("limit"));
        let report = if all == 0 || cx.nested { report } else { report.note(format!("{all} changed function{} compared.", if all == 1 { "" } else { "s" })) };
        Ok(if not == 0 { report } else { report.note(format!("{not} changed function{} not judged: too little of the old code is left to compare.", if not == 1 { "" } else { "s" })) })
    }
}

fn compare(r: &Run, was: &At, is: &At, (old, new): (&[Call], &[Call]), there: &[Moved], found: &[Option<Moved>]) -> Vec<Finding> {
    let (name, mut out) = (is.0.facts.qualified_name(is.1 as usize), vec![]);
    let find = |rule: &str, sev: Severity, m: &Moved, says: String| {
        let at = m.call.text.facts.line_of(m.call.fate.call.start);
        Finding::new(rule, sev, Location::of(&m.call.text.path, at), says, format!("{rule}:{}:{name}:{}", is.0.path, m.call.shown()))
    };
    // One lost `try` is one finding, however many calls it was around.
    let (mut uncaught, mut skipped): (Vec<&Moved>, Vec<&Moved>) = Default::default();
    // A call that is the only one of its name before and after is the same one,
    // whatever it is given now.
    let once = |a: &Call, b: &Moved| old.iter().filter(|x| x.name == a.name).count() == 1 && new.iter().filter(|x| x.name == b.call.name).count() == 1;
    for (a, b) in old.iter().zip(found) {
        let Some(b) = b else { out.extend(gone(was, is, a, new, there)); continue };
        let (f, g) = (a.fate, b.call.fate);
        if f.awaited && !b.awaited() && g.taken == Taken::Nobody && !r.prompt.contains(&*b.call.name) {
            out.push(find("await-dropped", Severity::Warning, b, format!("{name} no longer awaits {}, and nothing takes its result", b.call.shown())));
        } else if f.awaited && !g.awaited && b.through.is_empty() && !r.prompt.contains(&*b.call.name) && (g.asked || g.returned && f.caught == Sure::Yes && g.caught == Sure::Yes) {
            out.push(find("await-dropped", Severity::Warning, b, format!("{name} no longer awaits {}, {}", b.call.shown(), if g.asked { "and tests what is only a promise of a result" } else { "so its errors are no longer caught here" })));
        }
        if b.lost(a, |x| x.caught) && (a.same(&b.call) || once(a, b)) { uncaught.push(b); }
        if b.lost(a, |x| x.always) { skipped.push(b); }
    }
    if let Some(b) = uncaught.first() && !caught_above(r, is) {
        out.push(find("catch-dropped", Severity::Warning, b, format!("{name} caught errors of {} and now lets them out", several(&uncaught))));
    }
    if let Some(b) = skipped.first() {
        out.push(find("cleanup-dropped", Severity::Note, b, format!("{name} ran {} on every way out and now does on some only", several(&skipped))));
    }
    out.extend(reordered(r, was, is, old, found, &find));
    out
}
/// `defer f.Close()` is gone, and `f` is still made as it was.
fn gone(was: &At, is: &At, a: &Call, new: &[Call], there: &[Moved]) -> Option<Finding> {
    if a.fate.always != Sure::Yes { return None; }
    let callee = calls::plain(a.text.text(a.fate.callee));
    let what = callee.rsplit_once(['.', ':', '>']).map_or(callee.as_str(), |x| x.0).trim_end_matches([':', '-', '?']);
    if what.is_empty() || what.contains('(') { return None; }
    let part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '.');
    let speaks = |l: &str| l.match_indices(what).any(|(i, _)| !l[..i].ends_with(part) && !l[i + what.len()..].starts_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '$')));
    let (before, after) = (was.0.text(was.0.def(was.1).span), is.0.text(is.0.def(is.1).span));
    let first = calls::plain(before.lines().find(|l| speaks(l))?);
    // Not if that line is the clean-up itself, or if whoever calls gets it now.
    if first.contains(&callee) || !after.lines().any(|l| calls::plain(l) == first) { return None; }
    let handed = |s: &str| s.lines().any(|l| l.trim_start().strip_prefix("return").is_some_and(|r| r.split(',').any(|x| x.trim_matches(|c: char| c.is_whitespace() || c == ';') == what)));
    if handed(after) && !handed(before) { return None; }
    if new.iter().chain(there.iter().map(|m| &m.call)).any(|c| c.fate.always != Sure::No && speaks(c.text.text(c.fate.call))) { return None; }
    let name = is.0.facts.qualified_name(is.1 as usize);
    Some(Finding::new("cleanup-dropped", Severity::Note, Location::of(&is.0.path, is.0.facts.line_of(is.0.def(is.1).span.start)), format!("{name} ran {} on every way out and no longer does at all", a.shown()), format!("cleanup-dropped:{}:{name}:{}:gone", is.0.path, a.shown())))
}
/// `a(…), b(…) and 3 more`
fn several(v: &[&Moved]) -> String {
    let mut names: Vec<String> = vec![];
    for m in v { let s = m.call.shown(); if !names.contains(&s) { names.push(s); } }
    let more = names.len().saturating_sub(3);
    names.truncate(3);
    match (more, names.pop()) { (0, Some(l)) if !names.is_empty() => format!("{} and {l}", names.join(", ")), (0, l) => l.unwrap_or_default(), (n, l) => { names.extend(l); format!("{} and {n} more", names.join(", ")) } }
}
/// Does a function that calls this one catch its errors, which it did not do
/// before?
fn caught_above(r: &Run, is: &At) -> bool {
    let name = &is.0.def(is.1).name;
    let count = |k: &Known, t: &BTreeMap<String, std::sync::Arc<Text>>| k.iter().map(|(p, f)| f.calls.iter().filter(|c| c.caught != Sure::No && t[p].text(c.name) == name).count()).sum::<usize>();
    count(&r.new, &r.p.after) > count(&r.old, &r.p.before)
}
fn reordered(r: &Run, was: &At, is: &At, old: &[Call], found: &[Option<Moved>], find: &dyn Fn(&str, Severity, &Moved, String) -> Finding) -> Vec<Finding> {
    let guards = |k: &Known, at: &At| -> Vec<(String, aperture_flow::Guard)> { let d = at.0.def(at.1); k.get(&at.0.path).into_iter().flat_map(|f| &f.guards).filter(|g| d.span.contains(&g.test)).map(|g| (calls::plain(at.0.text(g.test)), *g)).collect() };
    let (before, after) = (guards(&r.old, was), guards(&r.new, is));
    let mut out = vec![];
    for (text, g) in &before {
        let (mut same, mut now) = (before.iter().filter(|x| x.0 == *text), after.iter().filter(|x| x.0 == *text));
        // Asked once in both, or it cannot be told which is which.
        let (Some(_), None, Some(h), None) = (same.next(), same.next(), now.next(), now.next()) else { continue };
        if let Some((_, b)) = old.iter().zip(found).filter_map(|(a, b)| Some((a, b.as_ref()?))).find(|(a, b)| b.through.is_empty() && g.before.contains(&a.fate.call) && b.call.fate.call.end <= h.1.test.start && a.fate.taken != Taken::Someone && h.1.before.end >= b.call.fate.call.end) {
            out.push(find("check-reordered", Severity::Note, b, format!("{} checked `{text}` before {}, and now after it", is.0.facts.qualified_name(is.1 as usize), b.call.shown())));
        }
    }
    out
}
