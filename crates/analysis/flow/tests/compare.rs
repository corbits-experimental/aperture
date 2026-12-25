//! The graphs against programs that really run. Whatever happens in a run must
//! be in the graphs, and whatever they call certain must happen in some run.
#[path = "compare/program.rs"]
mod program;
#[path = "compare/run.rs"]
mod run;
mod support;
use aperture_analysis_flow::*;
use aperture_module_api::LanguageModule;
use aperture_testkit::Rng;
use program::{Lang, Make, Program};
use run::{ENTRY, EXIT, FAILED, Run};
use rustc_hash::{FxHashMap, FxHashSet};

fn module(l: Lang) -> (&'static dyn LanguageModule, &'static str) {
    match l { Lang::Js => (&aperture_lang_typescript::TypeScript, "a.js"), Lang::Py => (&aperture_lang_python::Python, "a.py"), Lang::Go => (&aperture_lang_go::Go, "a.go") }
}
fn made(l: Lang, seed: u64, values: bool) -> (Program, FileFlow) {
    let mut r = Rng(seed);
    let size = 3 + r.below(if values { 14 } else { 9 }) as i32;
    let p = Make::program(&mut r, l, values, size);
    let (m, path) = module(l);
    let f = support::read(m, path, &p.src);
    assert!(f.gaps.is_empty(), "{:?}\n{}", f.gaps, p.src);
    (p, f)
}
/// Which pieces can follow which, without those left out in between: for each
/// set left out and each piece, those that ran before it, as bits.
struct Followed { avoid: Vec<u128>, before: Vec<Vec<u128>>, known: FxHashSet<Vec<usize>> }
impl Followed {
    fn new(avoid: &[u128], n: usize) -> Self { Followed { avoid: avoid.to_vec(), before: vec![vec![0; n]; avoid.len()], known: Default::default() } }
    fn watch(&mut self, p: &Program, r: &mut Rng, fails: bool, runs: usize, index: &FxHashMap<usize, usize>) {
        for _ in 0..runs {
            // The outermost function only: the others are read the same way.
            let t = Run::go(p, r, fails, 80).traces.swap_remove(0);
            if self.known.contains(&t) { continue; }
            for (out, before) in self.avoid.iter().zip(&mut self.before) {
                let mut now = 0u128;
                for x in &t { let i = index[x]; if out >> i & 1 == 1 { now = 0; } else { before[i] |= now; now |= 1 << i; } }
            }
            self.known.insert(t);
        }
    }
    fn saw(&self, c: usize, a: usize, b: usize) -> bool { self.before[c][b] >> a & 1 == 1 }
}
/// The first disagreement about execution order.
pub fn order(l: Lang, seed: u64) -> Option<String> {
    let (p, f) = made(l, seed, false);
    let mut r = Rng(seed ^ 0xabc);
    let mut all = vec![ENTRY, EXIT, FAILED];
    for _ in 0..100 { all.extend(Run::go(&p, &mut r, true, 80).traces.swap_remove(0)); all.sort_unstable(); all.dedup(); }
    all.extend((0..p.spans.len()).filter(|x| p.calls.contains(x) && f.function_at(p.spans[*x]) == 1));
    all.sort_unstable();
    all.dedup();
    if all.len() > 128 { return None; }
    let index: FxHashMap<usize, usize> = all.iter().enumerate().map(|(i, x)| (*x, i)).collect();
    let mut avoid = vec![0u128];
    for _ in 0..5 { avoid.push(all.iter().enumerate().filter(|(_, x)| **x < FAILED && r.below(3) == 0).map(|(i, _)| 1 << i).sum()); }
    let (mut plain, mut failing) = (Followed::new(&avoid, all.len()), Followed::new(&avoid, all.len()));
    let at = |i: usize| match all[i] { ENTRY => At::Entry(1), EXIT => At::Exit(1), FAILED => At::Failed(1), x => At::Code(p.spans[x]) };
    let say = |i: usize| match all[i] { ENTRY => "entry", EXIT => "exit", FAILED => "failed", x => p.spans[x].text(&p.src) };
    let mut got = vec![];
    for (c, out) in avoid.iter().enumerate() {
        let spans: Vec<_> = (0..all.len()).filter(|i| out >> i & 1 == 1).map(|i| p.spans[all[i]]).collect();
        for a in (0..all.len()).filter(|a| ![EXIT, FAILED].contains(&all[*a])) { for b in (0..all.len()).filter(|b| all[*b] != ENTRY) { got.push((c, a, b, f.path(at(a), at(b), &spans).map(|r| r.certain))); } }
    }
    let entry = index[&ENTRY];
    let mut last = None;
    // A way through many rare turns can still be missed here: with other seeds,
    // read a lone "never happens" for `Some(false)` before believing it.
    for runs in [150, 1500, 8000, 40_000, 400_000] {
        plain.watch(&p, &mut r, false, runs, &index);
        failing.watch(&p, &mut r, true, runs, &index);
        last = None;
        for (c, a, b, got) in got.iter().copied() {
            let (seen, failed) = (plain.saw(c, a, b), failing.saw(c, a, b));
            let wrong = |what: &str| Some(format!("seed {seed}: {} -> {} without {:?}: {what}, the graph says {got:?}\n{}", say(a), say(b), (0..all.len()).filter(|i| avoid[c] >> i & 1 == 1).map(say).collect::<Vec<_>>(), p.src));
            if (seen || failed) && got.is_none() { return wrong("happens"); }
            // Go puts calls off. Whether it did is not known where several ways
            // meet, so there the graph has more that is only possible.
            if seen && got != Some(true) && l != Lang::Go { return wrong("happens without errors"); }
            let runs_at_all = |x: &Followed| a == entry || x.saw(0, entry, a);
            if got == Some(true) && !seen && runs_at_all(&plain) || got.is_some() && l != Lang::Go && !failed && !seen && runs_at_all(&failing) { last = wrong("never happens"); break; }
        }
        if last.is_none() { break; }
    }
    last
}
/// The first disagreement about values.
pub fn values(l: Lang, seed: u64) -> Option<String> {
    let (p, f) = made(l, seed, true);
    let mut r = Rng(seed ^ 0xdef);
    let mut seen: FxHashSet<(usize, usize)> = Default::default();
    for _ in 0..200 { seen.extend(Run::go(&p, &mut r, true, 100).seen); }
    let wrong = |a: usize, b: usize, what: &str| Some(format!("seed {seed}: `{}` at {} ~> `{}` at {}: {what}\n{}", p.spans[a].text(&p.src), p.spans[a].start, p.spans[b].text(&p.src), p.spans[b].start, p.src));
    let mut all: Vec<_> = seen.iter().copied().collect();
    all.sort_unstable();
    let mut from: Vec<usize> = all.iter().map(|x| x.0).collect();
    from.dedup();
    let live: FxHashSet<usize> = all.iter().map(|x| x.1).collect();
    let mut open = vec![];
    for a in from {
        let to = f.values_from(&[p.spans[a]], &[]);
        let at = |b: usize| f.places_at(p.spans[b]).into_iter().filter_map(|q| to.iter().find(|x| x.place == q)).map(|x| x.certain).max();
        for (_, b) in all.iter().filter(|x| x.0 == a) { if at(*b).is_none() { return wrong(a, *b, "happens, but is not in the graph"); } }
        for b in live.iter().copied() { if at(b) == Some(true) && !seen.contains(&(a, b)) { open.push((a, b)); } }
    }
    for _ in 0..3 {
        if open.is_empty() { return None; }
        for i in 0..8000 { let s = Run::go(&p, &mut r, true, if i % 2 == 0 { 100 } else { 500 }).seen; open.retain(|x| !s.contains(x)); }
    }
    open.sort_unstable();
    open.first().and_then(|(a, b)| wrong(*a, *b, "called certain, but never happens"))
}
fn all(what: fn(Lang, u64) -> Option<String>, l: Lang, programs: u64) {
    let (from, n) = (std::env::var("SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(0), std::env::var("PROGRAMS").ok().and_then(|s| s.parse().ok()).unwrap_or(programs));
    use rayon::prelude::*;
    let mut wrong: Vec<(u64, String)> = (from..from + n).into_par_iter().filter_map(|s| what(l, s).map(|w| (s, w))).collect();
    // The shortest program is the easiest to read.
    wrong.sort_by_key(|w| w.1.len());
    assert!(wrong.is_empty(), "{} of {n} programs disagree\n{}", wrong.len(), wrong.iter().take(4).map(|w| w.1.as_str()).collect::<Vec<_>>().join("\n"));
}
#[test]
fn order_in_javascript() { all(order, Lang::Js, 300); }
#[test]
fn order_in_python() { all(order, Lang::Py, 200); }
#[test]
fn order_in_go() { all(order, Lang::Go, 200); }
#[test]
fn values_in_javascript() { all(values, Lang::Js, 300); }
#[test]
fn values_in_python() { all(values, Lang::Py, 200); }
