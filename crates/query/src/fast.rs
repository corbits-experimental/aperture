//! Answers a plan with operations on whole sets, and records what each did.
//!
//! A set that speaks of nothing around it is worked out once. A condition is
//! applied to all candidates at a time where that is possible, and to one
//! after the other where it is not.

use std::collections::{BTreeMap, VecDeque};
use crate::plan::{Cond, Op, Plan, Set, Source, Test, Way, plus};
use crate::net::Seen;
use crate::relation::{Database, Link, Val};
use crate::sets::{Bits, Found};
use aperture_model::{Error, Limit, Result, strongly_connected};
use rustc_hash::FxHashMap;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// One line of `explain`: what was done and how much was left.
#[derive(Clone, Debug)]
pub struct Step { pub depth: usize, pub label: String, pub yes: usize, pub may: usize, pub time: Duration }
/// Rows of things, in the order of the plan's items, each certain or not.
pub struct Answer { pub rows: Vec<(Vec<u32>, bool)>, pub steps: Vec<Step> }
impl Answer {
    /// The first thing of each row.
    pub fn found(&self) -> Found { let mut f = Found::default(); for (r, s) in &self.rows { f.add(r[0], *s); } f }
}
/// More rows than anyone wants, and than memory should hold.
pub(crate) const ROWS: Limit = Limit::new("query_rows", 2_000_000, "Rows that a query may have at any time; with more it stops with an error.").within(1, 1_000_000_000);
/// Part of the memory for sets that a query remembers for the things around
/// them; beyond, it forgets them and works them out again.
const REMEMBER: u64 = 20;

pub fn run(p: &Plan, db: &Database) -> Result<Answer> {
    evaluate(p, db, false)
}
/// A partial search cannot establish an empty relation or a zero count.
pub(crate) fn complete(p: &Plan, db: &Database) -> Result<Answer> {
    evaluate(p, db, true)
}
fn evaluate(p: &Plan, db: &Database, strict: bool) -> Result<Answer> {
    p.check()?;
    let p = &Plan { define: p.define.iter().map(|(n, s)| (n.clone(), turned(db, s.clone()))).collect(), find: p.find.iter().map(|(n, s)| (n.clone(), turned(db, s.clone()))).collect(), keep: p.keep.clone().map(|c| within(db, c)) };
    // Each part of the condition is applied as soon as all it speaks of is
    // known, and turned to ask from there.
    let vars: Vec<String> = p.find.iter().map(|f| f.0.clone()).collect();
    let mut keep: Vec<Vec<Cond>> = vec![vec![]; vars.len()];
    let mut all = vec![];
    fn flat(c: &Cond, out: &mut Vec<Cond>) { if let Cond::And(v) = c { for c in v { flat(c, out); } } else { out.push(c.clone()); } }
    if let Some(c) = &p.keep { flat(c, &mut all); }
    for c in all {
        let at = c.free().iter().map(|v| vars.iter().position(|x| x == v).unwrap()).max().unwrap_or(0);
        keep[at].push(toward(db, c, &vars[at]));
    }
    // What speaks of nothing else is asked once, not for each row.
    let (own, keep): (Vec<Cond>, Vec<Cond>) = keep.into_iter().zip(&p.find).map(|(all, (name, s))| {
        let alone = s.free().is_empty();
        let (own, rest): (Vec<Cond>, Vec<Cond>) = all.into_iter().partition(|c| alone && c.free().iter().all(|v| v == name));
        (Cond::And(own), Cond::And(rest))
    }).unzip();

    let mut r = Run::new(db);
    r.strict = strict;
    for (n, s) in &p.define {
        r.names.insert(n, Found::default());
        let again = s.mentions(n);
        loop {
            let from = r.steps.len();
            r.steps.push(Step { depth: 0, label: format!("define {n}"), yes: 0, may: 0, time: Duration::ZERO });
            r.depth = 1;
            let at = Instant::now();
            let f = (*r.set(s)?).clone();
            let (yes, may) = (f.yes.len(), f.may.len());
            let done = !again || f == r.names[n.as_str()];
            r.names.insert(n, f);
            if again { r.memo.clear(); r.own.clear(); }
            if done { let x = &mut r.steps[from]; (x.yes, x.may, x.time) = (yes, may, at.elapsed()); break; }
            // Only the last round is worth showing.
            r.steps.truncate(from);
        }
    }
    r.depth = 0;
    let most = db.limits.size(&ROWS);
    let mut rows: Vec<(Vec<u32>, bool)> = vec![(vec![], true)];
    for (i, (name, s)) in p.find.iter().enumerate() {
        let mut next = vec![];
        let (at, from) = (Instant::now(), r.steps.len());
        if i > 0 { r.steps.push(Step { depth: 0, label: format!("for each, {name}: {}", s.label()), yes: 0, may: 0, time: Duration::ZERO }); }
        let first = if s.free().is_empty() { r.env.clear(); r.depth = (i > 0) as usize; let of = r.set(s)?; let f = r.filter(&of.may, name, &own[i])?; Some(Rc::new(of.both(&f))) } else { None };
        r.depth = 0;
        let step = db.progress.step(format!("for each, {name}: {}", s.label()), rows.len());
        for (row, sure) in rows {
            step.tick()?;
            r.env = vars.iter().map(String::as_str).zip(row.iter().copied()).collect();
            let of = match &first { Some(f) => f.clone(), None => r.set(s)? };
            let f = if matches!(&keep[i], Cond::And(v) if v.is_empty()) { of.clone() } else { r.filter(&of.may, name, &keep[i])?.into() };
            if strict && (f.more || !f.open.is_empty()) {return Err(Error::invalid("incomplete search in derived predicate"));}
            for x in f.may.iter() { let mut row = row.clone(); row.push(x); next.push((row, sure && of.yes.has(x) && f.yes.has(x))); }
            if next.len() > most { return Err(Error::invalid(format!("more than {most} rows by `{name}`; relate it to what comes before, or narrow it (or raise `{}` under [limits])", ROWS.name))); }
        }
        if i > 0 { let x = &mut r.steps[from]; (x.yes, x.may, x.time) = (next.iter().filter(|r| r.1).count(), next.len(), at.elapsed()); }
        rows = next;
    }
    // What a loop that cannot fail left out must not look like an answer.
    db.progress.check()?;
    if strict && db.incomplete() { return Err(Error::invalid("incomplete search in derived predicate")); }
    Ok(Answer { rows, steps: r.steps })
}

/// Say the same so that it is a condition on `x`: from `a in callers of x` to
/// `x in callees of a`.
fn toward(db: &Database, c: Cond, x: &str) -> Cond {
    let me = |s: &Set| matches!(s, Set::Var(v) if v == x);
    match c {
        Cond::In(a, s) if a != x => match *s {
            Set::Var(v) if v == x => Cond::In(x.into(), Set::Var(a).into()),
            Set::Step { of, rel, back } if me(&of) => Cond::In(x.into(), Set::Step { of: Set::Var(a).into(), rel, back: !back }.into()),
            Set::Reach { of, rel, back, start, avoid: None } if me(&of) => Cond::In(x.into(), Set::Reach { of: Set::Var(a).into(), rel, back: !back, start, avoid: None }.into()),
            s => Cond::In(a, s.into()),
        },
        // For all of `x` at once, not for one after the other.
        Cond::Some(s) if matches!(&*s, Set::Linked { set, within: Some(_), least: 1, .. } if me(set)) => { let Set::Linked { rel, back, within: Some(to), .. } = *s else { unreachable!() }; toward(db, Cond::Link { var: x.into(), rel, back, to }, x) }
        // What is linked to it is little; what `to` picks for it may be all there is.
        Cond::Link { var, rel, back, to } if var == x && picks(&to, x) && steps(db, &rel, back) => Cond::Some(among(*to, x, &Set::Step { of: Set::Var(var).into(), rel, back }).into()),
        Cond::Link { var, rel, back, to } if var != x && me(&to) => Cond::Link { var: x.into(), rel, back: !back, to: Set::Var(var).into() },
        Cond::Compare(a, op, b, n) if a.0 != x && b.0 == x => Cond::Compare(b, op.turned(), a, -n),
        Cond::Not(c) => Cond::Not(toward(db, *c, x).into()),
        Cond::And(v) => Cond::And(v.into_iter().map(|c| toward(db, c, x)).collect()),
        Cond::Or(v) => Cond::Or(v.into_iter().map(|c| toward(db, c, x)).collect()),
        c => c,
    }
}

/// Does a condition in this set speak of `x`, so that it is another one for each?
fn picks(s: &Set, x: &str) -> bool {
    match s {
        Set::Where { set, var, cond } => var != x && (picks(set, x) || cond.free().iter().any(|v| v == x)),
        Set::Both(a, b) => picks(a, x) || picks(b, x),
        Set::Except(a, _) => picks(a, x),
        _ => false,
    }
}
/// What of `s` is in `few`, with the conditions asked of nothing else.
fn among(s: Set, x: &str, few: &Set) -> Set {
    match s {
        Set::Where { set, var, cond } => Set::Where { set: among(*set, x, few).into(), var, cond },
        Set::Both(a, b) if picks(&a, x) => Set::Both(among(*a, x, few).into(), b),
        Set::Both(a, b) => Set::Both(a, among(*b, x, few).into()),
        Set::Except(a, b) => Set::Except(among(*a, x, few).into(), b),
        s => Set::Both(few.clone().into(), s.into()),
    }
}
/// Can the links of one thing be asked for in this direction?
fn steps(db: &Database, rel: &str, back: bool) -> bool {
    db.get(rel).is_ok_and(|r| { let mut known = vec![false; r.columns().len()]; known.len() > 1 && { known[back as usize] = true; r.cost(&known).is_some() } })
}

/// The same set, with every condition inside it asked from the thing that it
/// picks. `functions g where x in g` starts at `x` then, not at each function.
fn turned(db: &Database, s: Set) -> Set {
    let b = |s: Box<Set>| Box::new(turned(db, *s));
    match s {
        Set::Where { set, var, cond } => { let cond = toward(db, within(db, *cond), &var).into(); Set::Where { set: b(set), var, cond } }
        Set::Both(x, y) => Set::Both(b(x), b(y)),
        Set::Either(x, y) => Set::Either(b(x), b(y)),
        Set::Except(x, y) => Set::Except(b(x), b(y)),
        Set::Step { of, rel, back } => Set::Step { of: b(of), rel, back },
        Set::Reach { of, rel, back, start, avoid } => Set::Reach { of: b(of), rel, back, start, avoid: avoid.map(b) },
        Set::Linked { set, rel, back, within, least } => Set::Linked { set: b(set), rel, back, within: within.map(b), least },
        Set::Cycle { set, rel } => Set::Cycle { set: b(set), rel },
        s @ (Set::From { .. } | Set::Name(_) | Set::Var(_)) => s,
    }
}
fn within(db: &Database, c: Cond) -> Cond {
    let b = |s: Box<Set>| Box::new(turned(db, *s));
    match c {
        Cond::In(v, s) => Cond::In(v, b(s)),
        Cond::Link { var, rel, back, to } => Cond::Link { var, rel, back, to: b(to) },
        Cond::Some(s) => Cond::Some(b(s)),
        Cond::Count(s, op, n) => Cond::Count(b(s), op, n),
        Cond::Not(c) => Cond::Not(within(db, *c).into()),
        Cond::And(v) => Cond::And(v.into_iter().map(|c| within(db, c)).collect()),
        Cond::Or(v) => Cond::Or(v.into_iter().map(|c| within(db, c)).collect()),
        c @ (Cond::Test { .. } | Cond::Compare(..)) => c,
    }
}

/// The relation, if this is all that `x` reaches by it.
fn round<'s>(s: &'s Set, x: &str) -> Option<&'s str> { match s { Set::Reach { of, rel, start: false, avoid: None, .. } if matches!(&**of, Set::Var(v) if v == x) => Some(rel), _ => None } }

/// From this many things on, what they reach is counted for all at once.
const MANY: usize = 200;
/// The links by which `x` reaches all of this set, less what is not in `rest`.
fn reach_of<'s>(s: &'s Set, x: &str, rest: &mut Vec<&'s Set>) -> Option<(&'s str, bool)> {
    match s {
        Set::Reach { back, .. } => round(s, x).map(|r| (r, *back)),
        Set::Where { set, var, cond } => { rest.push(set); match &**cond { Cond::In(v, s) if v == var => reach_of(s, x, rest), Cond::And(v) => match v.as_slice() { [Cond::In(v, s)] if v == var => reach_of(s, x, rest), _ => None }, _ => None } }
        Set::Both(a, b) => { let n = rest.len(); if let Some(r) = reach_of(a, x, rest) { rest.push(b); return Some(r); } rest.truncate(n); let r = reach_of(b, x, rest)?; rest.push(a); Some(r) }
        _ => None,
    }
}

type Scan<'a> = (&'a str, &'a [(usize, Test)], usize);
type Key = (*const Set, Vec<u32>);
struct Run<'a, 'd> {
    strict: bool,
    db: &'a Database<'d>, looks: std::cell::Cell<usize>, names: FxHashMap<&'a str, Found>,
    /// What each set was, for these things around it.
    scans: FxHashMap<Scan<'a>, *const Set>,
    memo: FxHashMap<Key, Rc<Found>>, free: FxHashMap<*const Set, Rc<Vec<String>>>,
    /// What a condition speaks of; and of those that speak of one thing
    /// alone, whom they were asked about and for whom they hold. That does
    /// not change with the things around, so it is asked once.
    speaks: FxHashMap<*const Cond, Rc<Vec<String>>>, own: FxHashMap<*const Cond, (Bits, Found)>,
    env: Vec<(&'a str, u32)>, steps: Vec<Step>, depth: usize,
    near: RefCell<FxHashMap<(String, bool), Near>>,
    /// Bytes that the sets in `memo` take, and may take.
    held: usize, memory: usize,
}
/// Certainly so, possibly so, and whether a search that could tell gave up.
type Sure = (bool, bool, bool);
/// The links of each thing that was asked for them, in one direction.
type Near = Rc<RefCell<FxHashMap<u32, Rc<[(u32, bool)]>>>>;
struct Links<'r, 'd> { by: Link<'r, 'd>, near: Option<Near> }
impl Links<'_, '_> {
    fn of(&self, i: u32, take: &mut dyn FnMut(u32, bool)) -> Result<()> {
        let Some(near) = &self.near else { return self.by.of(i, take) };
        let old = near.borrow().get(&i).cloned();
        let v = match old { Some(v) => v, None => { let mut v = vec![]; self.by.of(i, &mut |j, s| v.push((j, s)))?; let v: Rc<[(u32, bool)]> = v.into(); near.borrow_mut().insert(i, v.clone()); v } };
        for (j, s) in v.iter() { take(*j, *s); }
        Ok(())
    }
    /// See [`Link::spread`].
    fn spread(&self, i: u32, seen: &mut Seen, take: &mut dyn FnMut(u32, bool)) -> Result<()> { if self.near.is_some() { self.of(i, take) } else { self.by.spread(i, seen, take) } }
}
impl<'a, 'd> Run<'a, 'd> {
    fn new(db: &'a Database<'d>) -> Self { Run { strict: false, looks: Default::default(), held: 0, memory: db.limits.share(REMEMBER), db, names: FxHashMap::default(), scans: FxHashMap::default(), memo: FxHashMap::default(), free: FxHashMap::default(), speaks: FxHashMap::default(), own: FxHashMap::default(), env: vec![], steps: vec![], depth: 0, near: Default::default() } }
    /// Does anyone still wait for this? The clock is asked now and then.
    fn look(&self) -> Result<()> { let n = self.looks.get(); self.looks.set(n.wrapping_add(1)); if n & 63 == 0 { self.db.progress.check() } else { Ok(()) } }
    fn is(&self, v: &str) -> u32 { self.env.iter().rev().find(|e| e.0 == v).expect("checked").1 }
    fn set(&mut self, s: &'a Set) -> Result<Rc<Found>> {
        if let Set::Var(v) = s { let mut f = Found::default(); f.add(self.is(v), true); return Ok(f.into()); }
        let p: *const Set = s;
        let free = self.free(s);
        let mut key = (p, free.iter().map(|v| self.is(v)).collect::<Vec<_>>());
        if let Some(f) = self.memo.get(&key) { return Ok(f.clone()); }
        // Distinct branches can compile the same closed scan. Intern its
        // address so the normal memo budget and recursive resets still apply.
        if let Set::From { rel, tests, take } = s {
            key.0 = *self.scans.entry((rel, tests, *take)).or_insert(p);
            if key.0 != p && let Some(f) = self.memo.get(&key) { return Ok(f.clone()); }
        }
        // What is done for one row at a time is told by the line above it.
        let tell = self.env.is_empty();
        let (at, mine) = (Instant::now(), self.steps.len());
        if tell { self.steps.push(Step { depth: self.depth, label: s.label(), yes: 0, may: 0, time: Duration::ZERO }); }
        self.depth += 1;
        let mut f = self.make(s)?;
        // Of things that a condition picks, some may be missing.
        if !std::mem::take(&mut f.open).is_empty() { f.more = true; }
        if self.strict && f.more { return Err(Error::invalid("incomplete search in derived predicate")); }
        let f = Rc::new(f);
        self.depth -= 1;
        if tell { let x = &mut self.steps[mine]; (x.yes, x.may, x.time) = (f.yes.len(), f.may.len(), at.elapsed()); }
        self.held += f.bytes() + 100;
        if !free.is_empty() && self.held > self.memory { self.memo.retain(|k, _| k.1.is_empty()); self.held = self.memo.values().map(|f| f.bytes() + 100).sum::<usize>().min(self.memory / 2); }
        self.memo.insert(key, f.clone());
        Ok(f)
    }
    /// The links of a relation in one direction. Remembers them if it can be
    /// listed as a whole; what another one tells may depend on what was found
    /// before.
    fn links<'r>(&'r self, rel: &'r str, back: bool) -> Result<Links<'r, 'r>> where 'a: 'r {
        let r = self.db.get(rel)?;
        let by = self.db.link(rel, back)?;
        let near = if by.at_hand() { None } else { r.cost(&vec![false; r.columns().len()]).map(|_| self.near.borrow_mut().entry((rel.into(), back)).or_default().clone()) };
        Ok(Links { by, near })
    }
    fn step(&self, of: &Found, rel: &str, back: bool) -> Result<Found> {
        let mut out = Found::default();
        let links = self.links(rel, back)?;
        let mut seen = Seen::default();
        let by = self.db.get(rel)?;
        by.begin();
        for (i, sure) in of.iter() { self.look()?; links.spread(i, &mut seen, &mut |j, s| { out.add(j, s && sure); })?; }
        out.more = of.more || by.gave_up();
        Ok(out)
    }
    /// Links from here cost about this much each; `None` if impossible.
    fn price(&self, rel: &str, back: bool) -> Result<Option<f64>> {
        let r = self.db.get(rel)?;
        let mut known = vec![false; r.columns().len()];
        if known.len() < 2 { return Err(Error::invalid(format!("`{rel}` does not link two things"))); }
        known[back as usize] = true;
        Ok(r.cost(&known))
    }
    /// Which of `these` have a link to one of `to`, from whichever side is
    /// less work.
    fn linked(&self, these: &Bits, rel: &str, back: bool, to: &Found) -> Result<Found> {
        let (here, there) = (self.price(rel, back)?, self.price(rel, !back)?);
        if there.is_some_and(|t| here.is_none_or(|h| t * (to.may.len() as f64) < h * these.len() as f64)) {
            let f = self.step(to, rel, !back)?;
            return Ok(Found { yes: f.yes.and(these), may: f.may.and(these), more: false, open: if to.more { these.clone() } else { Bits::default() } });
        }
        let mut out = Found { open: if to.more { these.clone() } else { Bits::default() }, ..Default::default() };
        if let Some(net) = self.db.get(rel)?.net()? { return Ok(Found { open: out.open, ..net.linked(these, back, to) }); }
        let links = self.links(rel, back)?;
        for i in these.iter() { self.look()?; links.of(i, &mut |j, s| if to.may.has(j) { out.add(i, s && to.yes.has(j)); })?; }
        Ok(out)
    }
    fn make(&mut self, s: &'a Set) -> Result<Found> {
        Ok(match s {
            Set::Name(n) => self.names.get(n.as_str()).cloned().unwrap_or_default(),
            Set::Var(_) => unreachable!(),
            Set::From { rel, tests, take } => {
                let n = self.db.get(rel)?.columns().len();
                if *take >= n || tests.iter().any(|t| t.0 >= n) { return Err(Error::invalid(format!("`{rel}` has only {n} columns"))); }
                let mut known = vec![None; n];
                for (i, t) in tests { if let Test::Is(v) = t { known[*i] = Some(v.clone()); } }
                let mut out = Found::default();
                let want: Vec<bool> = (0..n).map(|c| c == *take || tests.iter().any(|t| t.0 == c)).collect();
                self.db.lookup(rel, &known, &want, &mut |r, s| if let (Some(t), Some(i)) = (Test::all(tests, r), r[*take].id()) { out.add(i, s && t); })?;
                out
            }
            Set::Both(a, b) => { let a = self.set(a)?; if a.may.is_empty() { Found { more: a.more, ..Default::default() } } else { a.both(&*self.set(b)?) } }
            Set::Either(a, b) => self.set(a)?.either(&*self.set(b)?),
            Set::Except(a, b) => { let a = self.set(a)?; if a.may.is_empty() { Found { more: a.more, ..Default::default() } } else { a.except(&*self.set(b)?) } }
            Set::Step { of, rel, back } => { let of = self.set(of)?; self.step(&of, rel, *back)? }
            Set::Reach { of, rel, back, start, avoid } => {
                let of = self.set(of)?;
                let avoid = avoid.as_ref().map(|a| self.set(a)).transpose()?;
                let mut out = if *start { (*of).clone() } else { Found::default() };
                // What becomes certain later must be walked again.
                let by = self.db.get(rel)?;
                by.begin();
                let mut todo = Line::default();
                for (i, sure) in of.iter() { todo.add(by.rank(i), (i, sure)); }
                let (links, mut seen) = (self.links(rel, *back)?, Seen::default());
                while let Some((i, sure)) = todo.next() {
                    self.look()?;
                    links.spread(i, &mut seen, &mut |j, s| {
                        let s = s && sure && !avoid.as_ref().is_some_and(|a| a.may.has(j));
                        if !avoid.as_ref().is_some_and(|a| a.yes.has(j)) && out.add(j, s) { todo.add(by.rank(j), (j, s)); }
                    })?;
                }
                out.more = of.more || by.gave_up();
                out
            }
            Set::Linked { set, rel, back, within, least } => {
                if *least == 0 { return Err(Error::invalid("at least 0 is always true")); }
                let set = self.set(set)?;
                if set.may.is_empty() { return Ok(Found { more: set.more, ..Default::default() }); }
                let within = within.as_ref().map(|w| self.set(w)).transpose()?;
                if *least == 1 && let Some(w) = &within { return Ok(set.both(&self.linked(&set.may, rel, *back, w)?)); }
                let mut out = Found { more: set.more || within.as_ref().is_some_and(|w| w.more), ..Default::default() };
                let links = self.links(rel, *back)?;
                for (i, sure) in set.iter() {
                    self.look()?;
                    let mut to: Vec<(u32, bool)> = vec![];
                    links.of(i, &mut |j, s| match &within { None => to.push((j, s)), Some(w) => if w.may.has(j) { to.push((j, s && w.yes.has(j))) } })?;
                    to.sort_unstable_by_key(|x| (x.0, !x.1));
                    to.dedup_by_key(|x| x.0);
                    if to.len() >= *least { out.add(i, sure && to.iter().filter(|x| x.1).count() >= *least); }
                }
                out
            }
            Set::Cycle { set, rel } => {
                let set = self.set(set)?;
                if let Some(net) = self.db.get(rel)?.net()? { return Ok(net.cycle(&set)); }
                // Everything that can be on a cycle with one of them.
                let mut seen = set.may.clone();
                let mut todo: Vec<u32> = seen.iter().collect();
                let mut edges: Vec<(u32, u32, bool)> = vec![];
                let links = self.links(rel, false)?;
                while let Some(i) = todo.pop() { self.look()?; links.of(i, &mut |j, s| { edges.push((i, j, s)); if seen.add(j) { todo.push(j); } })?; }
                let at: FxHashMap<u32, u32> = seen.iter().enumerate().map(|(p, i)| (i, p as u32)).collect();
                let ids: Vec<u32> = seen.iter().collect();
                let on = |sure: bool| -> Bits {
                    let mut adj = vec![vec![]; ids.len()];
                    for (a, b, s) in &edges { if *s || !sure { adj[at[a] as usize].push(at[b]); } }
                    strongly_connected(&adj).iter().filter(|c| c.len() > 1 || adj[c[0] as usize].contains(&c[0])).flatten().map(|i| ids[*i as usize]).collect()
                };
                Found { yes: set.yes.and(&on(true)), may: set.may.and(&on(false)), more: set.more, ..Default::default() }
            }
            Set::Where { set, var, cond } => { let of = self.set(set)?; let f = self.filter(&of.may, var, cond)?; of.both(&f) }
        })
    }

    fn free(&mut self, s: &'a Set) -> Rc<Vec<String>> { self.free.entry(s).or_insert_with(|| s.free().into()).clone() }
    fn speaks(&mut self, c: &'a Cond) -> Rc<Vec<String>> { self.speaks.entry(c).or_insert_with(|| c.free().into()).clone() }
    /// For which of `these`, called `x`, the condition holds.
    fn filter(&mut self, these: &Bits, x: &'a str, c: &'a Cond) -> Result<Found> {
        if self.env.is_empty() || matches!(c, Cond::And(_) | Cond::In(..)) || self.speaks(c).iter().any(|v| v != x) { return self.sift(these, x, c); }
        let (mut asked, mut found) = self.own.remove(&(c as *const Cond)).unwrap_or_default();
        let new = these.minus(&asked);
        if !new.is_empty() {
            let f = self.sift(&new, x, c)?;
            for (i, sure) in f.iter() { found.add(i, sure); }
            for i in f.open.iter() { found.open.add(i); }
            for i in new.iter() { asked.add(i); }
        }
        let out = Found { yes: these.and(&found.yes), may: these.and(&found.may), more: false, open: these.and(&found.open) };
        self.own.insert(c, (asked, found));
        Ok(out)
    }
    fn sift(&mut self, these: &Bits, x: &'a str, c: &'a Cond) -> Result<Found> {
        let whole = |these: &Bits, (yes, may, open): Sure| Found { more: false, open: if open { these.clone() } else { Bits::default() }, yes: if yes { these.clone() } else { Bits::default() }, may: if may { these.clone() } else { Bits::default() } };
        if these.is_empty() { return Ok(Found::default()); }
        let tell = self.env.is_empty() && !matches!(c, Cond::And(_));
        let (at, mine) = (Instant::now(), self.steps.len());
        if tell { self.steps.push(Step { depth: self.depth, label: c.label(), yes: 0, may: 0, time: Duration::ZERO }); self.depth += 1; }
        let mut all = None;
        let f = match c {
            Cond::And(v) => {
                // What takes one look at a set comes before what must be asked
                // for each thing.
                let mut v: Vec<&Cond> = v.iter().collect();
                v.sort_by_key(|c| match c { Cond::Test { .. } => 0, Cond::In(a, s) | Cond::Link { var: a, to: s, .. } if a == x && !self.free(s).iter().any(|v| v == x) => 1, Cond::Compare(..) => 2, _ => 3 });
                // The first one decides on all of them, so that nothing as
                // wide as the project is copied for a row.
                let mut v = v.into_iter();
                let Some(first) = v.next() else { return Ok(whole(these, (true, true, false))) };
                let mut out = self.filter(these, x, first)?;
                for c in v { if out.may.is_empty() { break; } let f = self.filter(&out.may, x, c)?; out = Found { may: f.may.clone(), ..out.both(&f) }; }
                out
            }
            Cond::Or(v) => { let mut out = Found::default(); for c in v { out = out.either(&self.filter(these, x, c)?); } out }
            Cond::Not(c) => { let f = self.filter(these, x, c)?; f.not(these) }
            // To reach oneself is to be on a cycle: one walk for all of them,
            // not one for each.
            Cond::In(a, s) if a == x && round(s, x).is_some_and(|r| self.db.get(r).and_then(|r| r.net()).is_ok_and(|n| n.is_some())) => {
                let net = self.db.get(round(s, x).expect("just seen"))?.net()?.expect("just seen");
                net.cycle(&Found { yes: these.clone(), may: these.clone(), ..Default::default() })
            }
            Cond::In(a, s) if a == x && !self.free(s).iter().any(|v| v == x) => { let s = self.set(s)?; Found { yes: these.and(&s.yes), may: these.and(&s.may), more: false, open: if s.more { these.clone() } else { Bits::default() } } }
            Cond::Link { var, rel, back, to } if var == x && !self.free(to).iter().any(|v| v == x) => { let to = self.set(to)?; self.linked(these, rel, *back, &to)? }
            Cond::Test { var, from, test } if var == x => self.tested(these, from, test)?,
            Cond::Compare(a, op, b, n) if a.0 == x && b.0 != x => {
                let mut out = Found::default();
                for (v, sure) in self.values(&b.1, self.is(&b.0))? {
                    let v = plus(v, *n);
                    let t = if *op == Op::Eq { Test::Is(v) } else { Test::Than(*op, v) };
                    let f = self.tested(these, &a.1, &t)?;
                    out = out.either(&Found { yes: if sure { f.yes } else { Bits::default() }, may: f.may, ..Default::default() });
                }
                out
            }
            Cond::Count(s, op, n) if self.env.is_empty() && these.len() >= MANY && { all = self.closure(these, x, s)?; all.is_some() } => {
                let v = all.expect("just seen");
                let mut out = Found::default();
                for (i, (yes, may)) in these.iter().zip(v) { let t = between(*op, yes as i64, may as i64, *n); if t.1 { out.add(i, t.0); } }
                out
            }
            _ if !self.speaks(c).iter().any(|v| v == x) => { let t = self.holds(c)?; whole(these, t) }
            _ => {
                let mut out = Found::default();
                // The outermost loop is the one to count.
                let step = self.env.is_empty().then(|| self.db.progress.step(c.label(), these.len()));
                for i in these.iter() {
                    match &step { Some(s) => s.tick()?, None => self.look()? }
                    self.env.push((x, i));
                    let t = self.holds(c)?;
                    self.env.pop();
                    if t.1 { out.add(i, t.0); }
                    if t.2 { out.open.add(i); }
                }
                out
            }
        };
        if tell { self.depth -= 1; let s = &mut self.steps[mine]; (s.yes, s.may, s.time) = (f.yes.len(), f.may.len(), at.elapsed()); }
        Ok(f)
    }
    /// How many things of `s` there are for each of `these`, if `s` is what `x`
    /// reaches by some links, and there are so many that one count for all of
    /// them is less work than a walk for each.
    fn closure(&mut self, these: &Bits, x: &str, s: &'a Set) -> Result<Option<Vec<(usize, usize)>>> {
        if these.len() < MANY { return Ok(None); }
        let mut rest = vec![];
        let Some((rel, back)) = reach_of(s, x, &mut rest) else { return Ok(None) };
        if rest.iter().any(|r| !self.free(r).is_empty()) { return Ok(None); }
        let mut to: Option<Found> = None;
        for r in rest { let f = self.set(r)?; to = Some(match to { Some(t) => t.both(&f), None => (*f).clone() }); }
        let Some(net) = self.db.get(rel)?.net()? else { return Ok(None) };
        net.reached(&these.iter().collect::<Vec<_>>(), back, to.as_ref(), &self.db.progress)
    }
    fn values(&self, from: &[Source], i: u32) -> Result<Vec<(Val, bool)>> { values(self.db, from, i) }
    fn tested(&self, these: &Bits, from: &[Source], test: &Test) -> Result<Found> {
        let mut out = Found::default();
        for s in from {
            let n = self.db.get(&s.rel)?.columns().len();
            let mut known = vec![None; n];
            let want: Vec<bool> = (0..n).map(|c| c == s.key || c == s.col).collect();
            for (c, v) in &s.with { known[*c] = Some(v.clone()); }
            if let Test::Is(v) = test {
                if !these.is_empty() && *v != Val::Unknown { self.db.get(&s.rel)?.prepare_filter(s.col); }
                known[s.col] = Some(v.clone());
            }
            let mask: Vec<bool> = known.iter().map(|k| k.is_some()).collect();
            // All at once, unless there are few or the relation cannot.
            let all = self.db.cost(&s.rel, &mask)?;
            known[s.key] = Some(Val::Id(0));
            let mask: Vec<bool> = known.iter().map(|k| k.is_some()).collect();
            let one = self.db.cost(&s.rel, &mask)?;
            if all.is_some_and(|a| one.is_none_or(|o| a < (o + 2.0) * 4.0 * these.len() as f64)) {
                known[s.key] = None;
                self.db.lookup(&s.rel, &known, &want, &mut |r, sure| if let Some(i) = r[s.key].id() && these.has(i) { let t = test.told(&r[s.col]); if t != Some(false) { out.add(i, sure && t.is_some()); } })?;
            } else {
                let step = self.env.is_empty().then(|| self.db.progress.step(format!("{} of each", s.rel), these.len()));
                for i in these.iter() { match &step { Some(s) => s.tick()?, None => self.look()? } known[s.key] = Some(Val::Id(i)); self.db.lookup(&s.rel, &known, &want, &mut |r, sure| { let t = test.told(&r[s.col]); if t != Some(false) { out.add(i, sure && t.is_some()); } })?; }
            }
        }
        Ok(out)
    }
    /// Is it certainly so, and is it possibly?
    fn holds(&mut self, c: &'a Cond) -> Result<Sure> {
        Ok(match c {
            Cond::In(v, s) => { let i = self.is(v); let s = self.set(s)?; (s.yes.has(i), s.may.has(i), s.more) }
            Cond::Link { var, rel, back, to } => { let these: Bits = [self.is(var)].into_iter().collect(); let to = self.set(to)?; let f = self.linked(&these, rel, *back, &to)?; (!f.yes.is_empty(), !f.may.is_empty(), !f.open.is_empty()) }
            Cond::Some(s) => { let s = self.set(s)?; (!s.yes.is_empty(), !s.may.is_empty(), s.more) }
            Cond::Count(s, op, n) => {
                let s = self.set(s)?;
                let t = between(*op, s.yes.len() as i64, if s.more { i64::MAX } else { s.may.len() as i64 }, *n);
                (t.0, t.1, false)
            }
            Cond::Test { var, from, test } => { let v = self.values(from, self.is(var))?; (v.iter().any(|(v, s)| *s && test.told(v) == Some(true)), v.iter().any(|(v, _)| test.told(v) != Some(false)), false) }
            Cond::Compare(a, op, b, n) => {
                let (x, mut y) = (self.values(&a.1, self.is(&a.0))?, self.values(&b.1, self.is(&b.0))?);
                for v in &mut y { v.0 = plus(std::mem::replace(&mut v.0, Val::Unknown), *n); }
                let some = |sure: bool| x.iter().any(|(a, s)| y.iter().any(|(b, t)| if sure { *s && *t && op.told(a, b) == Some(true) } else { op.told(a, b) != Some(false) }));
                (some(true), some(false), false)
            }
            Cond::Not(_) | Cond::And(_) | Cond::Or(_) => unreachable!("`filter` takes these apart"),
        })
    }
}
/// Compares a number known only to lie between two others.
pub fn between(op: Op, low: i64, high: i64, n: i64) -> (bool, bool) {
    match op {
        Op::Ge => (low >= n, high >= n), Op::Gt => (low > n, high > n), Op::Lt => (high < n, low < n), Op::Le => (high <= n, low <= n),
        Op::Eq => (low == n && high == n, low <= n && n <= high), Op::Ne => (high < n || low > n, !(low == n && high == n)),
    }
}
/// Traverse a functional endpoint. Uncertain references are useful for
/// candidate joins but cannot establish a definite projected value.
pub(crate) fn navigate(db:&Database, i:u32, via:&[crate::plan::Source], mut visit:impl FnMut(u32))->Result<Option<u32>> {
    let mut at=i;
    for s in via {
        let choices=values(db,std::slice::from_ref(s),at)?;
        let [(Val::Id(next),sure)]=choices.as_slice() else{return Ok(None)};
        visit(*next);
        if !sure{return Ok(None)}
        at=*next;
    }
    Ok(Some(at))
}
pub(crate) fn near(db:&Database,i:u32,via:&[crate::plan::Source])->Result<Option<u32>>{
    navigate(db,i,via,|_|{})
}
/// What a property is; more than one if it is written in several places.
pub fn values(db: &Database, from: &[Source], i: u32) -> Result<Vec<(Val, bool)>> {
    let mut out: Vec<(Val, bool)> = vec![];
    for s in from {
        let mut known = vec![None; db.get(&s.rel)?.columns().len()];
        let want: Vec<bool> = (0..known.len()).map(|c| c == s.col).collect();
        for (c, v) in &s.with { known[*c] = Some(v.clone()); }
        known[s.key] = Some(Val::Id(i));
        db.lookup(&s.rel, &known, &want, &mut |r, sure| match out.iter_mut().find(|o| o.0 == r[s.col]) { Some(o) => o.1 |= sure, None => out.push((r[s.col].clone(), sure)) })?;
    }
    Ok(out)
}
/// How many things a set holds for each row, if that is best worked out for all
/// of them at once.
pub fn count(db: &Database, p: &Plan, s: &Set, rows: &[&[u32]]) -> Result<Option<Vec<(usize, usize)>>> {
    if rows.len() < MANY || !p.define.is_empty() { return Ok(None); }
    let s = turned(db, s.clone());
    let free = s.free();
    let [x] = free.as_slice() else { return Ok(None) };
    let Some(col) = p.find.iter().position(|f| f.0 == *x) else { return Ok(None) };
    let mut r = Run::new(db);
    let these: Bits = rows.iter().map(|r| r[col]).collect();
    let Some(v) = r.closure(&these, x, &s)? else { return Ok(None) };
    let of: FxHashMap<u32, (usize, usize)> = these.iter().zip(v).collect();
    Ok(Some(rows.iter().map(|r| of[&r[col]]).collect()))
}
/// What each set holds for each row.
pub fn each(db: &Database, p: &Plan, sets: &[Set], rows: &[&[u32]]) -> Result<Vec<Vec<Rc<Found>>>> {
    let mut r = Run::new(db);
    // Definitions as `run` leaves them.
    let made: Vec<Found> = p.define.iter().enumerate().map(|(i, d)| Ok(run(&Plan { define: p.define[..=i].to_vec(), find: vec![("it".into(), Set::Name(d.0.clone()))], keep: None }, db)?.found())).collect::<Result<_>>()?;
    for (d, f) in p.define.iter().zip(made) { r.names.insert(&d.0, f); }
    rows.iter().map(|row| {
        r.env = p.find.iter().map(|f| f.0.as_str()).zip(row.iter().copied()).collect();
        sets.iter().map(|s| r.set(s)).collect()
    }).collect()
}

/// What to go on from, by rank and then by when it came.
struct Line<K, T>(BTreeMap<K, VecDeque<T>>);
impl<K, T> Default for Line<K, T> { fn default() -> Self { Line(BTreeMap::new()) } }
impl<K: Ord, T> Line<K, T> {
    fn add(&mut self, rank: K, x: T) { self.0.entry(rank).or_default().push_back(x); }
    fn next(&mut self) -> Option<T> { let mut e = self.0.first_entry()?; let x = e.get_mut().pop_front(); if e.get().is_empty() { e.remove(); } x }
}
/// The shortest ways from one of `from` that enter nothing in `avoid`, of the
/// lowest rank there is, with the fewest guesses: what `find … path` shows.
/// All of them come from one search, that goes on only as far as it has to.
pub struct Routes<'a, 'd> { db: &'a Database<'d>, way: &'a Way, avoid: &'a Bits, /// By certain links only, and by all.
    walks: [Walk; 2] }
struct Hop { to: u32, up: Option<(usize, bool)>, steps: u32, guesses: u32, done: bool }
#[derive(Default)]
struct Walk { hubs: Seen, /// Each step with the one before it, and if the link is certain.
    line: Vec<Hop>, /// The step to each thing so far.
    seen: FxHashMap<u32, usize>, /// By rank, then steps, then guesses.
    todo: Line<(u32, u32, u32), usize>, done: usize, /// The first step at each spot, and when the search came to it.
    at: FxHashMap<u32, (usize, usize)> }
impl<'a, 'd> Routes<'a, 'd> {
    pub fn new(db: &'a Database<'d>, way: &'a Way, from: &Bits, avoid: &'a Bits) -> Self {
        if let Ok(r) = db.get(&way.rel) { r.begin(); }
        // What a path starts from can come again if it is not one already.
        let rank = |i| db.get(&way.rel).map_or(0, |r| r.rank(i));
        let walk = || { let mut todo = Line::default(); for (k, i) in from.iter().enumerate() { todo.add((rank(i), 0, 0), k); } todo };
        let walk = || Walk { todo: walk(), line: from.iter().map(|i| Hop { to: i, up: None, steps: 0, guesses: 0, done: false }).collect(), seen: if way.rests { from.iter().enumerate().map(|(k, i)| (i, k)).collect() } else { Default::default() }, ..Default::default() };
        Routes { db, way, avoid, walks: [walk(), walk()] }
    }
    /// The steps to a thing, by certain links if there is such a way. Each
    /// says if the link to it is certain.
    pub fn to(&mut self, thing: u32) -> Result<Option<Vec<(u32, bool)>>> {
        let (db, mut ends) = (self.db, vec![]);
        let by = db.get(&self.way.rel)?;
        match self.way.end { Some((_, takes)) => db.link(takes, false)?.of(thing, &mut |i, _| ends.push(i))?, None => ends.push(thing) }
        let on = db.link(&self.way.rel, false)?;
        let at = self.way.end.as_ref().map(|e| db.link(&e.0, false)).transpose()?;
        for (w, guesses) in self.walks.iter_mut().zip([false, true]) {
            let mut best = ends.iter().filter_map(|e| w.at.get(e)).min().map(|b| b.1);
            while best.is_none() && let Some(k) = w.todo.next() {
                // It is in line twice if a better way to it was found.
                if std::mem::replace(&mut w.line[k].done, true) { continue; }
                let Hop { to: i, up, steps, guesses: before, .. } = w.line[k];
                w.done += 1;
                let when = w.done;
                if self.way.rests || up.is_some() {
                    let mut stand = |i: u32| { w.at.entry(i).or_insert((when, k)); if ends.contains(&i) { best = Some(k); } };
                    match &at { Some(at) => at.of(i, &mut |j, _| stand(j))?, None => stand(i) }
                }
                on.spread(i, &mut w.hubs, &mut |j, s| {
                    if !(s || guesses) || self.avoid.has(j) { return; }
                    let step = Hop { to: j, up: Some((k, s)), steps: steps + 1, guesses: before + !s as u32, done: false };
                    let at = *w.seen.entry(j).or_insert(w.line.len());
                    match w.line.get_mut(at) {
                        Some(old) if old.done || (old.steps, old.guesses) <= (step.steps, step.guesses) => return,
                        Some(old) => { w.todo.add((by.rank(j), step.steps, step.guesses), at); *old = step; }
                        None => { w.todo.add((by.rank(j), step.steps, step.guesses), at); w.line.push(step); }
                    }
                })?;
            }
            if best.is_some() {
                let mut out = vec![];
                while let Some(k) = best { let s = &w.line[k]; out.push((s.to, s.up.is_none_or(|u| u.1))); best = s.up.map(|u| u.0); }
                out.reverse();
                return Ok(Some(out));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn equivalent_scans_share_work_only_within_one_evaluation() {
        let visits = AtomicUsize::new(0);
        let mut db = Database::default();
        db.add(crate::vocabulary::Told::new("items", &["id", "value"], 10, |i, _, emit| {
            visits.fetch_add(1, Ordering::Relaxed);
            emit(&[Val::Id(i), Val::Int(i as i64)]);
            Some(())
        }));
        let scan = |n| Set::from("items", vec![(1, Test::Is(Val::Int(n)))], 0);
        let (a, b, c) = (scan(1), scan(1), scan(2));
        let mut run = Run::new(&db);
        assert!(run.set(&a).unwrap().yes.has(1));
        assert!(run.set(&b).unwrap().yes.has(1));
        assert_eq!(visits.load(Ordering::Relaxed), 10);
        assert!(run.set(&c).unwrap().yes.has(2));
        assert_eq!(visits.load(Ordering::Relaxed), 20);
        assert!(Run::new(&db).set(&a).unwrap().yes.has(1));
        assert_eq!(visits.load(Ordering::Relaxed), 30);
    }
}
