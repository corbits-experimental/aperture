//! Which call of the new function was which of the old one?

use aperture_core::pairs::Text;
use aperture_flow::{Fate, Sure, Taken};
use std::sync::Arc;

#[derive(Clone)]
pub struct Call<'a> { pub text: &'a Arc<Text>, pub fate: Fate, /// As it is called now.
    pub name: String, callee: String, given: Vec<String> }
pub fn plain(s: &str) -> String { s.split_whitespace().collect::<Vec<_>>().join(" ") }
fn words(s: &str) -> Vec<String> {
    let mut v: Vec<String> = s.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$')).filter(|w| !w.is_empty()).map(String::from).collect();
    v.sort_unstable();
    v
}
impl<'a> Call<'a> {
    pub fn new<'n>(text: &'a Arc<Text>, fate: Fate, now: impl Fn(&str) -> Option<&'n str>) -> Self {
        let name = text.text(fate.name);
        Call { text, fate, name: now(name).unwrap_or(name).to_string(), callee: plain(text.text(fate.callee)), given: words(fate.arguments.map_or("", |a| text.text(a))) }
    }
    /// `store.put(…)`
    pub fn shown(&self) -> String {
        let c: String = if self.callee.chars().count() > 40 { format!("…{}", self.text.text(self.fate.name)) } else { self.callee.clone() };
        format!("{c}({})", if self.given.is_empty() { "" } else { "…" })
    }
    /// Is it made on the same object, and given much the same?
    pub fn same(&self, o: &Call) -> bool {
        let on = |c: &Call| { let s = c.callee.trim_start_matches("this.").trim_start_matches("self."); s[..s.len() - s.rsplit(['.', ':', '>']).next().map_or(0, str::len)].to_string() };
        on(self) == on(o) && self.like(o) >= 0.5
    }
    /// From 0 to 1: how much of what is written is the same.
    fn like(&self, o: &Call) -> f64 {
        let share = |a: &[String], b: &[String]| {
            if a.is_empty() && b.is_empty() { return 1.0; }
            let (mut i, mut j, mut n) = (0, 0, 0);
            while i < a.len() && j < b.len() { match a[i].cmp(&b[j]) { std::cmp::Ordering::Equal => { n += 1; i += 1; j += 1 } std::cmp::Ordering::Less => i += 1, _ => j += 1 } }
            2.0 * n as f64 / (a.len() + b.len()) as f64
        };
        0.7 * share(&self.given, &o.given) + 0.3 * if self.callee == o.callee { 1.0 } else { share(&words(&self.callee), &words(&o.callee)) }
    }
}
/// A call, and the calls that lead to the function it is in now.
#[derive(Clone)]
pub struct Moved<'a> { pub call: Call<'a>, pub through: Vec<Fate> }
impl Moved<'_> {
    /// Does surely nothing see to it any more, neither here nor on the way
    /// here? That the function is handed to others excuses it, unless they got
    /// it before.
    pub fn lost(&self, was: &Call, f: impl Fn(&Fate) -> Sure) -> bool {
        let to = |c: &Call| c.fate.handed.map(|s| plain(c.text.text(s)));
        let same = to(was).is_some() && to(was) == to(&self.call);
        f(&was.fate) == Sure::Yes && std::iter::once(&self.call.fate).chain(&self.through).all(|x| match f(x) { Sure::No => true, Sure::Elsewhere => same, _ => false })
    }
    pub fn awaited(&self) -> bool { self.call.fate.awaited || self.call.fate.taken != Taken::Nobody }
}
/// For each old call the new one that is most like it, each taken once: those
/// that are most alike first, and among equals in their order.
pub fn matched<'a>(old: &[Call<'a>], new: &[Call<'a>], there: &[Moved<'a>]) -> Vec<Option<Moved<'a>>> {
    let all: Vec<Moved<'a>> = new.iter().map(|c| Moved { call: c.clone(), through: vec![] }).chain(there.iter().cloned()).collect();
    let (n, m) = (old.len().max(1) as f64, new.len().max(1) as f64);
    let mut close: Vec<(f64, usize, usize)> = old.iter().enumerate().flat_map(|(i, a)| all.iter().enumerate().filter(move |(_, b)| a.name == b.call.name).map(move |(j, b)| {
        // Where it stands decides only between equals.
        let near = if j < new.len() { 1.0 - (i as f64 / n - j as f64 / m).abs() } else { 0.0 };
        (a.like(&b.call) + 0.05 * near, i, j)
    })).collect();
    close.sort_by(|a, b| b.0.total_cmp(&a.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    let (mut out, mut used) = (vec![None; old.len()], vec![false; all.len()]);
    for (_, i, j) in close { if out[i].is_none() && !used[j] { used[j] = true; out[i] = Some(all[j].clone()); } }
    out
}
