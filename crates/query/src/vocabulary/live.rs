//! Relations that read what they tell from where it is, so that they take
//! next to no memory however large the project.

use crate::net::{Draft, Net};
use crate::relation::{Relation, Take, Val, wants};
use aperture_model::{Error, Result};
use rayon::prelude::*;
use rustc_hash::FxHasher;
use std::hash::{Hash, Hasher};
use super::{AnalysisContext, Setting};
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// A relation between two things, worked out once, when first asked.
pub struct Linked<'a> { name: &'static str, columns: [&'static str; 2], make: Box<dyn Fn() -> Result<Draft> + 'a>, net: OnceLock<std::result::Result<Arc<Net>, String>>,
    keep: Option<&'a AnalysisContext<'a>>, by_name: bool }
impl<'a> Linked<'a> {
    pub fn new(name: &'static str, columns: [&'static str; 2], make: impl Fn() -> Result<Draft> + 'a) -> Self { Linked { name, columns, make: Box::new(make), net: OnceLock::new(), keep: None, by_name: true } }
    /// For the next questions too, until the index changes. Not for what
    /// leads to things that were numbered for this question alone.
    pub fn kept(mut self, s: &'a Setting<'a>) -> Self { self.keep = Some(s.cx); self.by_name = s.by_name; self }
    fn get(&self) -> Result<&Net> { self.net.get_or_init(|| {
        let make = || (self.make)().map(Draft::done);
        match self.keep { Some(cx) => cx.kept(&format!("links {}{}", self.name, if self.by_name { "" } else { " without names" }), make), None => make().map(Arc::new) }.map_err(|e| e.to_string())
    }).as_deref().map_err(|e| Error::invalid(e.trim_start_matches("invalid: ").to_string())) }
}
impl Relation for Linked<'_> {
    fn name(&self) -> &str { self.name }
    fn columns(&self) -> &[&'static str] { &self.columns }
    fn cost(&self, known: &[bool]) -> Option<f64> { Some(self.net.get().and_then(|r| r.as_ref().ok()).map_or_else(|| if known.contains(&true) { 4.0 } else { 10_000.0 }, |n| n.cost(known))) }
    fn rows(&self, known: &[Option<Val>], _: &[bool], take: Take) -> Result<()> {
        let net = self.get()?;
        let mut give = |a: u32, b: u32, sure: bool| { let r = [Val::Id(a), Val::Id(b)]; if known.iter().zip(&r).all(|(k, v)| k.as_ref().is_none_or(|k| k == v)) { take(&r, sure); } };
        match (&known[0], &known[1]) {
            (Some(k), _) => if let Some(a) = k.id() { net.each(a, false, &mut |b, s| give(a, b, s)) },
            (_, Some(k)) => if let Some(b) = k.id() { net.each(b, true, &mut |a, s| give(a, b, s)) },
            _ => for a in 0..net.things() { net.each(a, false, &mut |b, s| give(a, b, s)); },
        }
        Ok(())
    }
    fn net(&self) -> Result<Option<&Net>> { self.get().map(Some) }
}

/// What is asked of one thing.
pub struct Want<'k> { known: &'k [Option<Val>], want: &'k [bool] }
impl Want<'_> {
    pub fn wants(&self, c: usize) -> bool { wants(self.want, c) }
    /// The same for text that takes looking up.
    pub fn say<'t>(&self, c: usize, t: impl FnOnce() -> &'t str) -> Option<Val> { if self.known[c].is_none() && !self.wants(c) { Some(Val::Int(0)) } else { self.text(c, t()) } }
    /// This text for this column; none if another one is asked for, which
    /// ends the row before any of it is copied.
    pub fn text(&self, c: usize, t: &str) -> Option<Val> {
        match &self.known[c] { Some(Val::Text(k)) => (**k == *t).then(|| Val::Text(k.clone())), Some(_) => None, None => Some(if self.wants(c) { Val::text(t) } else { Val::Int(0) }) }
    }
}
type Tell<'a> = Box<dyn Fn(u32, &Want, &mut dyn FnMut(&[Val])) -> Option<()> + Sync + 'a>;
/// Facts told by each thing, the first column, whenever they are asked for.
pub struct Told<'a> { name: &'static str, columns: &'static [&'static str], count: u32, /// Things beyond those numbered up to `count`.
    more: Box<dyn Fn() -> Vec<u32> + 'a>, extra: OnceLock<Vec<u32>>, tell: Tell<'a>, /// See [`Relation::open`].
    open: Option<usize>,
    /// For each column that is asked for often: things by what they
    /// say, as a number, and how many different ones there are.
    by: Vec<OnceLock<(Vec<(u32, u32)>, f64)>>, asked: Vec<AtomicU32> }
/// After so many questions about what a column says, it is put in order.
const OFTEN: u32 = 12;
/// Things that are asked together.
const PART: u32 = 8_192;
fn number(v: &Val) -> u32 { let mut h = FxHasher::default(); v.hash(&mut h); (h.finish() >> 32) as u32 }
/// The rows of one thing that fit.
fn ask(tell: &Tell, i: u32, known: &[Option<Val>], want: &[bool], take: &mut dyn FnMut(&[Val])) {
    tell(i, &Want { known, want }, &mut |r| if known.iter().zip(r).all(|(k, v)| k.as_ref().is_none_or(|k| k == v)) { take(r); });
}
impl<'a> Told<'a> {
    /// `tell` gives the rows of a thing that is below `count`; it may stop
    /// with `None` as soon as one cannot be what is asked for.
    pub fn new(name: &'static str, columns: &'static [&'static str], count: usize, tell: impl Fn(u32, &Want, &mut dyn FnMut(&[Val])) -> Option<()> + Sync + 'a) -> Self {
        Told { name, columns, count: count as u32, more: Box::new(Vec::new), extra: OnceLock::new(), tell: Box::new(tell), open: None, by: columns.iter().map(|_| OnceLock::new()).collect(), asked: columns.iter().map(|_| AtomicU32::new(0)).collect() }
    }
    /// This column may be unknown.
    pub fn open(self, column: usize) -> Self { Told { open: Some(column), ..self } }
    pub fn more(self, more: impl Fn() -> Vec<u32> + 'a) -> Self { Told { more: Box::new(more), ..self } }
    fn extra(&self) -> &[u32] { self.extra.get_or_init(|| (self.more)()) }
    /// Every row that fits, a few parts of all things at a time.
    fn all(&self, known: &[Option<Val>], want: &[bool], take: &mut dyn FnMut(&[Val])) {
        let (n, extra, count, tell) = (self.columns.len(), self.extra(), self.count, &self.tell);
        let end = count + extra.len() as u32;
        let parts: Vec<u32> = (0..end.div_ceil(PART)).collect();
        // Only what is asked for is carried over.
        let carried: Vec<usize> = (0..n).filter(|c| *c == 0 || known[*c].is_some() || wants(want, *c)).collect();
        let mut row = vec![Val::Int(0); n];
        for some in parts.chunks(64) {
            let found: Vec<Vec<Val>> = some.par_iter().map(|p| {
                let mut out = vec![];
                for i in p * PART..((p + 1) * PART).min(end) { ask(tell, if i < count { i } else { extra[(i - count) as usize] }, known, want, &mut |r| out.extend(carried.iter().map(|c| r[*c].clone()))); }
                out
            }).collect();
            for f in found {
                let mut f = f.into_iter();
                while let Some(first) = f.next() {
                    row[0] = first;
                    for (c, v) in carried[1..].iter().zip(&mut f) { row[*c] = v; }
                    take(&row);
                }
            }
        }
    }
    /// The things that say so in this column, and maybe a few others.
    fn saying(&self, c: usize, v: &Val) -> &[(u32, u32)] {
        let (by, n) = (&self.order(c).0, number(v));
        let from = by.partition_point(|x| x.0 < n);
        &by[from..from + by[from..].partition_point(|x| x.0 == n)]
    }
    fn order(&self, c: usize) -> &(Vec<(u32, u32)>, f64) {
        self.by[c].get_or_init(|| {
            let mut all = vec![];
            let want: Vec<bool> = (0..self.columns.len()).map(|x| x == 0 || x == c).collect();
            self.all(&vec![None; self.columns.len()], &want, &mut |r| all.push((number(&r[c]), r[0].id().expect("a thing"))));
            all.par_sort_unstable();
            all.dedup();
            let different = all.chunk_by(|a, b| a.0 == b.0).count();
            (all, different as f64)
        })
    }
}
impl Relation for Told<'_> {
    fn prepare_filter(&self,column:usize){
        if column!=0 && self.by[column].get().is_none() && self.asked[column].fetch_add(1,Relaxed)>=OFTEN {
            self.order(column);
        }
    }
    fn name(&self) -> &str { self.name }
    fn columns(&self) -> &[&'static str] { self.columns }
    fn open(&self) -> Option<usize> { self.open }
    fn cost(&self, known: &[bool]) -> Option<f64> {
        let n = self.count as f64;
        if known[0] { return Some(1.0); }
        Some((1..known.len()).filter(|c| known[*c]).filter_map(|c|self.by[c].get()).map(|index|n / index.1.max(1.0)).fold(n, f64::min))
    }
    fn rows(&self, known: &[Option<Val>], want: &[bool], take: Take) -> Result<()> {
        let mut take = |r: &[Val]| take(r, true);
        if let Some(k) = &known[0] { if let Some(i) = k.id() && (i < self.count || self.extra().contains(&i)) { ask(&self.tell, i, known, want, &mut take); } return Ok(()); }
        // To look at everything once is as good as putting it in order first.
        let ready = (1..known.len()).filter_map(|c| { let k = known[c].as_ref()?; (self.asked[c].fetch_add(1, Relaxed) > OFTEN || self.by[c].get().is_some()).then(|| self.saying(c, k)) }).min_by_key(|v| v.len());
        match ready { Some(v) => for (_, i) in v { ask(&self.tell, *i, known, want, &mut take); }, None => self.all(known, want, &mut take) }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_filters_build_one_index_without_work_during_costing() {
        let reads=AtomicU32::new(0);
        let r=Told::new("pairs",&["source","target"],100,|i,_,take|{
            reads.fetch_add(1,Relaxed);
            take(&[Val::Id(i),Val::Int(i as i64)]);
            Some(())
        });
        for _ in 0..100 {assert_eq!(r.cost(&[false,true]),Some(100.));}
        assert_eq!(reads.load(Relaxed),0);
        for _ in 0..100 {r.prepare_filter(1);}
        assert_eq!(reads.load(Relaxed),100);
        assert_eq!(r.cost(&[false,true]),Some(1.));
        let mut got=vec![];
        r.rows(&[None,Some(Val::Int(45))],&[],&mut |r,_|got.push(r[0].clone())).unwrap();
        assert_eq!(got,vec![Val::Id(45)]);
        assert_eq!(reads.load(Relaxed),101);
    }
}
