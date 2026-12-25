//! Runs the programs. Conditions go either way at random, unseen code does at
//! random what it could do, and every value carries marks of where it was made.
use super::program::*;
use aperture_testkit::Rng;
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::{BTreeMap, BTreeSet};

pub const ENTRY: usize = usize::MAX;
pub const EXIT: usize = usize::MAX - 1;
pub const FAILED: usize = usize::MAX - 2;

#[derive(Clone, Default, Debug)]
struct V { marks: BTreeSet<usize>, /// Everything can hold something, even a text.
    object: Option<usize>, function: Option<usize> }
enum Go { On, Break(Option<usize>), Continue(Option<usize>), Return(V), Fail(V), Stop }
type R<T> = Result<T, Go>;
type Names = FxHashMap<usize, usize>;

pub struct Run<'a> {
    p: &'a Program, r: &'a mut Rng,
    /// Unseen code may fail.
    fails: bool,
    left: u32,
    /// One call in so many fails.
    odds: usize,
    /// Of eight conditions so many hold.
    often: usize,
    cells: Vec<V>, heap: Vec<BTreeMap<String, V>>, made: Vec<(&'a [S], Names)>,
    /// What ran in each call of a function.
    pub traces: Vec<Vec<usize>>,
    at: Vec<usize>,
    /// (where it was made, where it was seen)
    pub seen: FxHashSet<(usize, usize)>,
    later: Vec<Vec<usize>>,
}
impl<'a> Run<'a> {
    pub fn go(p: &'a Program, r: &'a mut Rng, fails: bool, steps: u32) -> Run<'a> {
        let odds = [2, 6, 20][r.below(3)];
        let mut x = Run { odds, often: [1, 4, 4, 7][r.below(4)], p, r, fails, left: steps, cells: vec![], heap: vec![], made: vec![], traces: vec![], at: vec![], seen: Default::default(), later: vec![] };
        let mut n = Names::default();
        // Two parameters: here different objects, each with something in it.
        for (v, id) in &p.given {
            let v0 = x.make(*id, BTreeMap::new());
            let inner = x.make(*id, BTreeMap::new());
            x.put(&v0, "a".into(), inner);
            x.look(*id, &v0);
            x.cells.push(v0);
            n.insert(*v, x.cells.len() - 1);
        }
        let _ = x.function(&p.body, n);
        x
    }
    fn coin(&mut self) -> bool { self.r.below(8) < self.often }
    fn step(&mut self) -> R<()> { if self.left == 0 { return Err(Go::Stop); } self.left -= 1; Ok(()) }
    fn mark(&mut self, e: usize) { let t = *self.at.last().unwrap(); self.traces[t].push(e); }
    fn function(&mut self, b: &'a [S], names: Names) -> R<V> {
        self.at.push(self.traces.len());
        self.traces.push(vec![ENTRY]);
        self.later.push(vec![]);
        let mut n = names;
        let mut out = self.block(b, &mut n);
        if !matches!(out, Go::Stop) { while let Some(d) = self.later.last_mut().unwrap().pop() { self.mark(d); if self.breaks() { out = Go::Fail(V::default()); } else if self.fails && matches!(out, Go::Fail(_)) && self.r.below(4) == 0 { out = Go::On; } } }
        self.later.pop();
        let out = match out {
            Go::Fail(v) => { self.mark(FAILED); Err(Go::Fail(v)) }
            Go::Stop => Err(Go::Stop),
            Go::Return(v) => { self.mark(EXIT); Ok(v) }
            _ => { self.mark(EXIT); Ok(V::default()) }
        };
        self.at.pop();
        out
    }
    fn breaks(&mut self) -> bool { self.fails && self.r.below(self.odds) == 0 }

    /// All marks on a value and on what is in it.
    fn all(&self, v: &V) -> BTreeSet<usize> {
        let (mut marks, mut todo, mut done) = (v.marks.clone(), vec![v.object], BTreeSet::new());
        while let Some(o) = todo.pop() { if let Some(o) = o && done.insert(o) { for v in self.heap[o].values() { marks.extend(&v.marks); todo.push(v.object); } } }
        marks
    }
    fn look(&mut self, id: usize, v: &V) { for m in self.all(v) { self.seen.insert((m, id)); } }
    fn get(&mut self, o: &V, f: &str) -> V {
        let Some(i) = o.object else { return V { marks: o.marks.clone(), ..Default::default() } };
        if !self.heap[i].contains_key(f) { let v = self.nothing(); self.heap[i].insert(f.into(), v); }
        let mut v = self.heap[i][f].clone();
        v.marks.extend(&o.marks);
        v
    }
    fn index(&mut self, o: &V, i: &E) -> String { if let X::Text = i.kind { format!("t{}", i.id) } else { self.some_name(o) } }
    fn some_name(&mut self, o: &V) -> String {
        let k: Vec<String> = o.object.map_or(vec![], |i| self.heap[i].keys().cloned().collect());
        if k.is_empty() || self.r.below(4) == 0 { ["a", "b", "0"][self.r.below(3)].into() } else { k[self.r.below(k.len())].clone() }
    }
    fn put(&mut self, o: &V, f: String, v: V) { if let Some(i) = o.object { self.heap[i].insert(f, v); } }
    /// A value that comes from nowhere.
    fn nothing(&mut self) -> V { self.heap.push(BTreeMap::new()); V { object: Some(self.heap.len() - 1), ..Default::default() } }
    fn with(&mut self, marks: BTreeSet<usize>) -> V { V { marks, ..self.nothing() } }
    fn make(&mut self, id: usize, fields: BTreeMap<String, V>) -> V { self.heap.push(fields); V { marks: [id].into(), object: Some(self.heap.len() - 1), ..Default::default() } }

    fn test(&mut self, e: &'a E, n: &mut Names) -> R<bool> {
        Ok(match &e.kind {
            X::Not(a) => !self.test(a, n)?,
            X::And(a, b) => self.test(a, n)? && self.test(b, n)?,
            X::Or(a, b) => self.test(a, n)? || self.test(b, n)?,
            _ => { self.e(e, n)?; self.coin() }
        })
    }
    fn e(&mut self, e: &'a E, n: &mut Names) -> R<V> {
        self.step()?;
        let v = self.value(e, n)?;
        self.look(e.id, &v);
        Ok(v)
    }
    fn value(&mut self, e: &'a E, n: &mut Names) -> R<V> {
        let mixed = |x: &mut Self, l: &[&V]| { let m = l.iter().flat_map(|v| x.all(v)).chain([e.id]).collect(); x.with(m) };
        Ok(match &e.kind {
            X::Text => self.with([e.id].into()),
            X::Var(v) => match n.get(v) { Some(c) => self.cells[*c].clone(), None => self.nothing() },
            X::Field(o, f) => { let o = self.e(o, n)?; self.may_fail()?; self.get(&o, f) }
            X::Maybe(o, f) => { let o = self.e(o, n)?; if self.coin() { self.nothing() } else { self.get(&o, f) } }
            X::Any(o, i) => { let o = self.e(o, n)?; self.e(i, n)?; self.may_fail()?; let f = self.index(&o, i); self.get(&o, &f) }
            X::Object(p, rest) => {
                let mut all = BTreeMap::new();
                if let Some(r) = rest { let r = self.e(r, n)?; self.may_fail()?; if let Some(o) = r.object { for (k, mut v) in self.heap[o].clone() { v.marks.extend(&r.marks); all.insert(k, v); } } }
                for (f, e) in p { let v = self.e(e, n)?; all.insert(f.to_string(), v); }
                self.make(e.id, all)
            }
            X::List(l) => { let mut all = BTreeMap::new(); for (i, e) in l.iter().enumerate() { let v = self.e(e, n)?; all.insert(i.to_string(), v); } self.make(e.id, all) }
            X::Plus(a, b) => { let (a, b) = (self.e(a, n)?, self.e(b, n)?); mixed(self, &[&a, &b]) }
            X::Not(a) => { let a = self.e(a, n)?; mixed(self, &[&a]) }
            X::Choose(c, a, b) => if self.test(c, n)? { self.e(a, n)? } else { self.e(b, n)? },
            X::And(a, b) | X::Or(a, b) | X::Empty(a, b) => { let v = self.e(a, n)?; if self.coin() { self.e(b, n)? } else { v } }
            X::Call(l) => { let mut a = vec![]; for e in l { a.push(self.e(e, n)?); } self.unseen(e.id, a)? }
            X::Method(o, l) => { let mut a = vec![self.e(o, n)?]; self.may_fail()?; for e in l { a.push(self.e(e, n)?); } self.unseen(e.id, a)? }
            X::Run(f) => {
                let made = n.get(f).and_then(|c| self.cells[*c].function);
                self.mark(e.id);
                let Some(i) = made else { return Ok(V::default()) };
                let (b, names) = self.made[i].clone();
                let mut v = self.function(b, names)?;
                v.marks.insert(e.id);
                v
            }
            X::Assign(t, e) => { let to = self.target(t, n)?; let v = self.e(e, n)?; self.store(t, to, v.clone(), n)?; v }
        })
    }
    fn may_fail(&mut self) -> R<()> { if self.fails && self.r.below(25) == 0 { Err(Go::Fail(self.nothing())) } else { Ok(()) } }
    /// Code that is not here: it can change what it is given, give any of it
    /// back, or throw it.
    fn unseen(&mut self, id: usize, given: Vec<V>) -> R<V> {
        self.mark(id);
        let own = self.with([id].into());
        let mut within: Vec<V> = given.clone();
        let mut i = 0;
        while i < within.len() && within.len() < 12 { if let Some(o) = within[i].object { for v in self.heap[o].values() { let mut v = v.clone(); v.marks.extend(&within[i].marks); within.push(v); } } i += 1; }
        let any = |x: &mut Self| if within.is_empty() || x.coin() { own.clone() } else { let mut v = within[x.r.below(within.len())].clone(); v.marks.insert(id); v };
        if self.r.below(3) == 0 && !within.is_empty() { let o = within[self.r.below(within.len())].clone(); let f = self.some_name(&o); let v = any(self); self.put(&o, f, v); }
        let out = any(self);
        if self.breaks() { return Err(Go::Fail(out)); }
        if self.r.below(3) > 0 { return Ok(own); }
        Ok(out)
    }

    fn target(&mut self, t: &'a T, n: &mut Names) -> R<Option<(V, String)>> {
        Ok(match t {
            T::Var(..) => None,
            T::Field(o, f, _) => Some((self.e(o, n)?, f.to_string())),
            T::Any(o, i, _) => { let o = self.e(o, n)?; self.e(i, n)?; let f = self.index(&o, i); Some((o, f)) }
        })
    }
    fn store(&mut self, t: &'a T, to: Option<(V, String)>, v: V, n: &mut Names) -> R<()> {
        let (T::Var(_, id) | T::Field(.., id) | T::Any(.., id)) = t;
        if to.is_some() { self.may_fail()?; }
        self.look(*id, &v);
        match (t, to) { (T::Var(x, _), _) => if let Some(c) = n.get(x) { self.cells[*c] = v; }, (_, Some((o, f))) => self.put(&o, f, v), _ => {} }
        Ok(())
    }
    fn name(&mut self, v: usize, value: V, n: &mut Names) {
        // A block's name is new each time it is declared, a function's is not.
        if self.p.text == Lang::Py && let Some(c) = n.get(&v) { self.cells[*c] = value; return; }
        self.cells.push(value);
        n.insert(v, self.cells.len() - 1);
    }
    fn pattern(&mut self, p: &'a P, v: V, n: &mut Names) -> R<()> {
        match p {
            P::Name(x, id) => { self.look(*id, &v); self.name(*x, v, n); }
            P::Default(p, e) => { let v = if self.coin() { self.e(e, n)? } else { v }; self.pattern(p, v, n)?; }
            P::Parts(l) => { self.may_fail()?; for (f, p) in l { let x = self.get(&v, f); self.pattern(p, x, n)?; } }
            P::List(l) => { self.may_fail()?; for (i, p) in l.iter().enumerate() { let x = self.get(&v, &i.to_string()); self.pattern(p, x, n)?; } }
        }
        Ok(())
    }

    fn block(&mut self, b: &'a [S], n: &mut Names) -> Go {
        for s in b { match self.s(s, n) { Ok(Go::On) => {} Ok(g) | Err(g) => return g } }
        Go::On
    }
    fn s(&mut self, s: &'a S, n: &mut Names) -> R<Go> {
        self.step()?;
        let label = |l: &Option<usize>, x: &Option<usize>| x.is_none() || x == l;
        match s {
            S::Do(e) => { self.e(e, n)?; }
            S::Let(p, e) => { let v = self.e(e, n)?; self.pattern(p, v, n)?; }
            S::Set(t, e) => if self.p.text == Lang::Py { let v = self.e(e, n)?; let to = self.target(t, n)?; self.store(t, to, v, n)?; } else { let to = self.target(t, n)?; let v = self.e(e, n)?; self.store(t, to, v, n)?; },
            S::Add(t, e) => {
                let to = self.target(t, n)?;
                let old = match (t, &to) { (T::Var(v, _), _) => n.get(v).map_or(V::default(), |c| self.cells[*c].clone()), (_, Some((o, f))) => { let (o, f) = (o.clone(), f.clone()); self.get(&o, &f) } _ => V::default() };
                let v = self.e(e, n)?;
                let v = { let m = self.all(&old).into_iter().chain(self.all(&v)).collect(); self.with(m) };
                self.store(t, to, v, n)?;
            }
            S::Delete(e, f) => { let o = self.e(e, n)?; self.may_fail()?; if let Some(o) = o.object { self.heap[o].remove(*f); } }
            S::If(t, a, b) => { let b = if self.test(t, n)? { a } else { b }; return Ok(self.block(b, n)); }
            S::While(l, t, b) => while match t { Some(t) => self.test(t, n)?, None => true } {
                self.step()?;
                match self.block(b, n) { Go::On => {} Go::Break(x) if label(l, &x) => break, Go::Continue(x) if label(l, &x) => {} g => return Ok(g) }
            },
            S::DoWhile(b, t) => loop {
                self.step()?;
                match self.block(b, n) { Go::On | Go::Continue(None) => {} Go::Break(None) => break, g => return Ok(g) }
                if !self.test(t, n)? { break; }
            },
            S::For(l, p, e, b) => {
                let v = self.e(e, n)?;
                while { if self.p.text != Lang::Go { self.may_fail()?; } self.coin() } {
                    self.step()?;
                    let f = self.some_name(&v);
                    let x = self.get(&v, &f);
                    self.pattern(p, x, n)?;
                    match self.block(b, n) { Go::On => {} Go::Break(x) if label(l, &x) => break, Go::Continue(x) if label(l, &x) => {} g => return Ok(g) }
                }
            }
            S::Switch(e, cases) => {
                self.e(e, n)?;
                let mut to = None;
                for (i, (t, _)) in cases.iter().enumerate() { if let Some(t) = t { self.e(t, n)?; if self.coin() { to = Some(i); break; } } }
                let Some(to) = to.or(cases.iter().position(|c| c.0.is_none())) else { return Ok(Go::On) };
                let to = if self.p.text == Lang::Go { to..to + 1 } else { to..cases.len() };
                for c in &cases[to] { match self.block(&c.1, n) { Go::On => {} Go::Break(None) => break, g => return Ok(g) } }
            }
            S::Break(l) => return Ok(Go::Break(*l)),
            S::Continue(l) => return Ok(Go::Continue(*l)),
            S::Return(e) => { let v = match e { Some(e) => self.e(e, n)?, None => V::default() }; return Ok(Go::Return(v)); }
            S::Throw(e) => { let v = self.e(e, n)?; return Ok(Go::Fail(v)); }
            S::Try(b, c, f) => {
                let mut out = self.block(b, n);
                if let (Some((v, id, b)), Go::Fail(x)) = (c, &out) && (self.p.text == Lang::Js || self.r.below(3) > 0) {
                    let x = x.clone();
                    self.look(*id, &x);
                    self.name(*v, x, n);
                    out = self.block(b, n);
                }
                if let Some(f) = f && !matches!(out, Go::Stop) { match self.block(f, n) { Go::On => {} g => out = g } }
                return Ok(out);
            }
            S::Block(b) => return Ok(self.block(b, n)),
            S::Closure(v, b) => { self.made.push((b, n.clone())); let f = V { function: Some(self.made.len() - 1), ..Default::default() }; self.name(*v, f, n); }
            S::Defer(e) => { self.later.last_mut().unwrap().push(e.id); }
        }
        Ok(Go::On)
    }
}
