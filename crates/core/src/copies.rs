//! Which functions are copies of each other, whatever their names?

use aperture_model::*;
use aperture_module_api::*;
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::OnceLock;

pub(crate) const PLACES: Limit = Limit::new("passage_places", 200, "Places that each short run of tokens is compared at when looking for copied passages; one that stands in more is common and starts no passage.").within(2, 1_000_000);
pub(crate) const PAIRS: Limit = Limit::new("clone_pairs", 200, "Functions that each one is compared with for each hash they share, the next smaller ones first.").within(1, 10_000_000);
/// Similarity from which one counts as a copy, unless a tool lets its user say.
pub const ALIKE: f64 = 0.85;
/// Tokens below which a likeness says nothing.
pub const LEAST: usize = 50;
/// Share of a function's token sequences that are unlike each other, below
/// which it repeats itself, as a table does. Its shape then says little.
const VARIED: f64 = 0.5;
/// Unlike sequences below which this holds for any function, however short.
const FEW: f64 = 30.0;
/// Share of the words of two functions that repeat themselves which both must
/// have for one to be a copy of the other.
const COMMON: f64 = 0.3;

/// A function and what tells its form.
pub struct Form<'a> { pub node: Node<'a>, /// In tokens.
    pub size: u32, shape: u64, prints: Vec<u32>, words: OnceLock<FxHashSet<u64>> }
impl Form<'_> {
    pub fn same(&self, o: &Form) -> bool { self.shape == o.shape }
    /// From 0 to 1; below 1 it is estimated.
    pub fn like(&self, o: &Form) -> f64 { if self.same(o) { 1.0 } else { self.prints.iter().zip(&o.prints).filter(|(a, b)| a == b).count() as f64 / self.prints.len() as f64 } }
    /// Whether one is a copy of the other. Names may differ, unless there is
    /// little else: all tables have one shape.
    fn copies(&self, cx: &AnalysisContext, o: &Form, least: f64) -> Option<f64> {
        let like = self.like(o);
        (like >= least && (self.varied() || o.varied() || self.common(cx, o) >= COMMON)).then_some(like)
    }
    /// Estimated from the smallest hashes: the more there are, the smaller.
    fn varied(&self) -> bool {
        let sum: f64 = self.prints.iter().map(|p| *p as f64 / u32::MAX as f64).sum();
        (self.prints.len() as f64 - 1.0) / sum >= FEW.max(VARIED * self.size as f64)
    }
    fn words(&self, cx: &AnalysisContext) -> &FxHashSet<u64> {
        self.words.get_or_init(|| {
            let src = cx.files.source(self.node.path()).unwrap_or_default();
            let own = src.get(self.node.start as usize..self.node.end as usize).unwrap_or_default();
            own.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| w.len() > 1).map(|w| stable_hash(w.as_bytes())).collect()
        })
    }
    fn common(&self, cx: &AnalysisContext, o: &Form) -> f64 {
        let (a, b) = (self.words(cx), o.words(cx));
        let both = a.intersection(b).count();
        // Where the text is not to be had, the shape decides.
        if a.is_empty() || b.is_empty() { 1.0 } else { both as f64 / (a.len() + b.len() - both) as f64 }
    }
    fn holds(&self, o: &Form) -> bool { self.node.path() == o.node.path() && self.node.start <= o.node.start && o.node.end <= self.node.end }
}
/// The functions that are large enough to compare, the largest first.
pub fn forms<'a>(cx: &AnalysisContext, g: &'a CodeGraph, least: usize, ok: impl Fn(&Node<'_>) -> bool) -> Vec<Form<'a>> {
    let mut by: FxHashMap<&str, Vec<Node<'a>>> = FxHashMap::default();
    for (_, n) in g.symbols().filter(|(_, n)| SymbolKind::parse(n.sub()).is_some_and(|k| k.is_callable()) && ok(n)) { by.entry(n.path()).or_default().push(n); }
    let mut v: Vec<Form> = by.into_par_iter().flat_map_iter(|(p, v)| {
        let f = cx.files.facts(p);
        v.into_iter().filter_map(|n| {
            let d = f.as_ref()?.defs.iter().find(|d| d.name_span.start == n.name_start() && d.name == n.name())?;
            (d.nodes as usize >= least && !d.fingerprint.is_empty()).then(|| Form { node: n, prints: d.fingerprint.clone(), size: d.nodes, shape: d.shape_hash, words: OnceLock::new() })
        }).collect::<Vec<_>>()
    }).collect();
    v.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| (&a.node.path(), a.node.start).cmp(&(&b.node.path(), b.node.start))));
    v
}
/// The one most like it, if any is a copy: of the same language, and neither
/// more than twice as large as the other.
pub fn closest<'f, 'a>(cx: &AnalysisContext, f: &Form, all: &'f [Form<'a>], least: f64) -> Option<(f64, &'f Form<'a>)> {
    all.par_iter().filter(|o| o.node.id != f.node.id && o.node.lang() == f.node.lang() && o.size <= f.size * 2 && f.size <= o.size * 2).filter_map(|o| Some((f.copies(cx, o, least)?, o)))
        .max_by(|a, b| a.0.total_cmp(&b.0).then(a.1.same(f).cmp(&b.1.same(f))).then_with(|| (&b.1.node.path(), b.1.node.start).cmp(&(&a.1.node.path(), a.1.node.start))))
}
/// Copies, each group around its largest member so that likeness never chains:
/// that one, and the others with how like it they are.
pub fn groups(cx: &AnalysisContext, all: &[Form], least: f64) -> Vec<(usize, Vec<(usize, f64)>)> {
    // Near copies share at least one band of two hashes with high
    // probability. One band after another, and only pairs that are alike
    // are kept: candidates are many times as many.
    let pairs = cx.limit(&PAIRS);
    let mut near: Vec<(u32, u32)> = vec![];
    for b in 0..all.iter().map(|d| d.prints.len().div_ceil(2)).max().unwrap_or(0) {
        let mut band: Vec<([u32; 2], u32)> = all.iter().enumerate().filter_map(|(i, d)| Some(([*d.prints.get(2 * b)?, *d.prints.get(2 * b + 1)?], i as u32))).collect();
        band.par_sort_unstable();
        near.par_extend((0..band.len()).into_par_iter().flat_map_iter(|k| {
            let (w, i) = band[k];
            let d = &all[i as usize];
            band[k + 1..].iter().take(pairs).take_while(move |x| x.0 == w).filter(move |x| { let e = &all[x.1 as usize]; !d.holds(e) && d.copies(cx, e, least).is_some() }).map(move |x| (i, x.1))
        }));
        near.par_sort_unstable();
        near.dedup();
    }
    let mut used = FxHashSet::default();
    let mut out = vec![];
    for (i, d) in all.iter().enumerate() {
        if used.contains(&(i as u32)) { continue; }
        let from = near.partition_point(|x| x.0 < i as u32);
        let group: Vec<(usize, f64)> = near[from..].iter().take_while(|x| x.0 == i as u32).filter(|x| !used.contains(&x.1)).map(|x| (x.1 as usize, d.like(&all[x.1 as usize]))).collect();
        if group.is_empty() { continue; }
        used.extend(group.iter().map(|g| g.0 as u32));
        out.push((i, group));
    }
    out
}

/// The tokens of files for [`passages`], and where each stands. Without `names`
/// the shape alone counts.
pub fn texts(cx: &AnalysisContext, files: &[Node<'_>], names: bool) -> (Vec<Vec<Span>>, Vec<Vec<u64>>) {
    files.par_iter().map(|f| {
        let src = cx.files.source(f.path()).unwrap_or_default();
        // Files that need the same things import the same things. No passage
        // goes past an import, so each is unlike all else.
        let imports: Vec<Span> = cx.files.facts(f.path()).map(|x| x.imports.iter().map(|i| i.span).collect()).unwrap_or_default();
        let lang = stable_hash(f.lang().as_bytes());
        cx.files.tokens(f.path(), &src).into_iter().map(|(s, shape)| (s, match imports.iter().any(|i| i.contains(&s)) {
            true => stable_hash(format!("{}:{}", f.path(), s.start).as_bytes()),
            false if names => src.get(s.start as usize..s.end as usize).map_or(shape, |t| stable_hash(t.as_bytes())) ^ lang,
            false => shape ^ lang,
        })).unzip()
    }).unzip()
}
/// Where a run of tokens stands: the text, its first token, and the one after
/// its last.
pub type Run = (u32, u32, u32);
/// Runs of at least `least` tokens that stand in several places, each as long
/// as it can be, the most copied text first. Runs of one group do not overlap.
pub fn passages(cx: &AnalysisContext, texts: &[Vec<u64>], least: usize) -> Vec<Vec<Run>> { repeated(texts, least, cx.limit(&PLACES)) }
fn repeated(texts: &[Vec<u64>], least: usize, places: usize) -> Vec<Vec<Run>> {
    // Any run of `least` tokens has in it a short one that starts at a
    // multiple of `step`, so only those are kept to be found again.
    let step = (least / 2).max(1);
    let short = least + 1 - step;
    let hash = |w: &[u64]| { let mut h = StableHasher::default(); w.iter().for_each(|x| h.write_u64(*x)); h.finish() as u64 };
    let mut known: Vec<(u64, u32, u32)> = texts.par_iter().enumerate().flat_map_iter(|(f, t)| (0..t.len()).step_by(step).filter_map(move |i| Some((hash(t.get(i..i + short)?), f as u32, i as u32)))).collect();
    known.par_sort_unstable();
    let mut pairs: Vec<(Run, Run)> = texts.par_iter().enumerate().flat_map_iter(|(f, t)| {
        let mut out: Vec<(Run, Run)> = vec![];
        // How far each other place was followed already, by its distance.
        let mut done: FxHashMap<(u32, i64), u32> = FxHashMap::default();
        for (i, w) in t.windows(short).enumerate() {
            let k = hash(w);
            let from = known.partition_point(|x| x.0 < k);
            let same = known[from..].iter().take_while(|x| x.0 == k).take(places + 1).count();
            if same > places { continue; }
            for &(_, g, j) in &known[from..from + same] {
                let (g_, j_) = (g as usize, j as usize);
                if (g_, j_) <= (f, i) || done.get(&(g, j as i64 - i as i64)).is_some_and(|e| *e > i as u32) { continue; }
                let u = &texts[g_];
                let apart = if g_ == f { j_ - i } else { usize::MAX };
                let back = (0..i.min(j_)).take_while(|b| t[i - 1 - b] == u[j_ - 1 - b]).count();
                let on = t[i..].iter().zip(&u[j_..]).take_while(|(a, b)| a == b).count();
                done.insert((g, j as i64 - i as i64), (i + on) as u32);
                // `a, a, a, a` is like itself at every step.
                let size = (back + on).min(apart);
                if size < least { continue; }
                let (a, b) = (i - back, j_ - back);
                out.push(((f as u32, a as u32, (a + size) as u32), (g, b as u32, (b + size) as u32)));
            }
        }
        out
    }).collect();
    pairs.par_sort_unstable();
    // The same text belongs together, wherever it was found.
    let mut by: FxHashMap<u64, Vec<Run>> = FxHashMap::default();
    for (a, b) in pairs { by.entry(hash(&texts[a.0 as usize][a.1 as usize..a.2 as usize])).or_default().extend([a, b]); }
    let mut all: Vec<Vec<Run>> = by.into_values().map(|mut v| {
        v.sort_unstable();
        v.dedup();
        let mut last: Option<Run> = None;
        v.retain(|r| { let free = last.is_none_or(|l| l.0 != r.0 || l.2 <= r.1); if free { last = Some(*r); } free });
        v
    }).filter(|v| v.len() > 1).collect();
    let tokens = |r: &Run| (r.2 - r.1) as usize;
    all.sort_by(|a, b| (tokens(&b[0]) * (b.len() - 1)).cmp(&(tokens(&a[0]) * (a.len() - 1))).then_with(|| tokens(&b[0]).cmp(&tokens(&a[0]))).then_with(|| a.cmp(b)));
    // A group says something new if most of one of its runs is in none before.
    let mut told: Vec<Vec<bool>> = texts.iter().map(|t| vec![false; t.len()]).collect();
    all.retain(|v| {
        let new = v.iter().any(|r| told[r.0 as usize][r.1 as usize..r.2 as usize].iter().filter(|x| !**x).count() * 2 > tokens(r));
        if new { for r in v { told[r.0 as usize][r.1 as usize..r.2 as usize].fill(true); } }
        new
    });
    all
}

#[cfg(test)]
mod tests {
    use super::repeated;
    #[test]
    fn a_passage_is_found_wherever_it_starts() {
        for at in 0..40u64 {
            let own = |s: u64, n: u64| (0..n).map(move |i| s * 10_000 + i);
            let copy: Vec<u64> = (1..=30).collect();
            let a: Vec<u64> = own(1, at).chain(copy.clone()).chain(own(2, 9)).collect();
            let b: Vec<u64> = own(3, 13).chain(copy.clone()).collect();
            let c: Vec<u64> = own(4, 5).chain(copy.clone()).chain(own(5, at)).chain(copy).collect();
            let (at, all) = (at as u32, repeated(&[a, b, c], 20, 100));
            assert_eq!(all, [vec![(0, at, at + 30), (1, 13, 43), (2, 5, 35), (2, 35 + at, 65 + at)]], "{at}");
        }
    }
    #[test]
    fn what_repeats_itself_does_not_overlap() {
        let all = repeated(&[vec![7; 100]], 20, 1000);
        assert!(all.iter().flatten().all(|r| r.2 - r.1 >= 20) && all.iter().all(|v| v.windows(2).all(|w| w[0].2 <= w[1].1)), "{all:?}");
        assert!(repeated(&[(0..100).collect(), (100..200).collect()], 20, 100).is_empty());
    }
}
