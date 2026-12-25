//! Where values go: inside a file as its flow says, into the functions that
//! are called and back to the call they came from, into other methods by way
//! of the object, and into the files that import a variable.

use crate::files::{File, Files, To};
use crate::given::Told;
use crate::stored::{Id, Run, Stored};
use aperture_flow::{Been, Ask, NAMES, ANY, Held, How, NONE, Onward, Position};
use aperture_model::*;
use aperture_query::relation::Database;
use aperture_query::vocabulary::{About, Search, Setting, Supplier, callable};
use aperture_query::words::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

pub struct Data;
const STEPS: Steps = Steps { enter: "data from", stands: "data at", takes: "data into", covers: "data covers", loose: "data anyhow", enter_loose: "data from", guess: Some("data guess"), near: None };
impl Supplier for Data {
    fn words(&self) -> Words {
        Words { along: vec![Along { word: "data", of: &["code", "part", "call", "parameter", "function"], rel: "data", rests: true, steps: Some(STEPS) }], ..Default::default() }
    }
    fn relations<'a>(&self, s: &'a Setting<'a>, db: &mut Database<'a>) {
        let w = Rc::new(Walk::new(s, Rc::new(Files::new(s))));
        macro_rules! add { ($name:expr, $of:expr, |$i:ident, $w:ident| $e:expr) => {{ let $w = w.clone(); db.add(About::links($name, &[$of, "to"], move |$i| $e)); }}; }
        { let (w, by) = (w.clone(), w.clone()); db.add(About::links("data from", &["thing", "to"], move |i| w.enter(i)).limited(Rc::new(Unread(by)))); }
        // The surest ways first.
        macro_rules! links { ($name:expr, |$i:ident, $w:ident| $e:expr) => {{ let ($w, by) = (w.clone(), w.clone()); db.add(About::links($name, &["step", "to"], move |$i| $e).ranked(move |i| by.guesses(i)).limited(w.clone())); }}; }
        links!("data", |i, w| w.next(i).to_vec());
        links!("data anyhow", |i, w| w.next(i).iter().map(|x| (x.0, true)).collect());
        add!("data guess", "step", |i, w| w.guessed(i));
        add!("data at", "step", |i, w| w.state(i).map(|x| (w.spot(x.file, x.place), true)).into_iter().collect());
        add!("data into", "thing", |i, w| w.takes(i).to_vec());
        add!("data covers", "thing", |i, w| w.covers(i));
    }
}

/// Calls that a value has gone into, the last one last. It comes back out of
/// the same ones. Of deep calls the outer ones are forgotten.
pub(crate) const CALLS: Limit = Limit::new("data_calls", 2, "Calls within calls that a data path comes back out of the same way as it went in; of deeper ones, any call of the function counts.").within(1, ROOM as u64);
/// So many there is room for.
const ROOM: usize = 4;
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Through { calls: [u32; ROOM], len: u8, lost: bool, /// One bit for each call: the function may be running for another one by
    /// now, as the value has been in a variable around it.
    apart: u8 }
impl std::hash::Hash for Through {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        for two in self.calls.as_chunks::<2>().0 { h.write_u64((two[0] as u64) << 32 | two[1] as u64); }
        h.write_u32((self.len as u32) << 16 | (self.apart as u32) << 8 | self.lost as u32);
    }
}
impl Through {
    pub fn into(mut self, call: u32, most: u8) -> Self {
        if self.len >= most { self.calls.copy_within(1.., 0); self.len -= 1; self.apart >>= 1; self.lost = true; }
        self.calls[self.len as usize] = call;
        self.len += 1;
        self
    }
    pub fn out(mut self) -> Option<(u32, Self)> { self.len = self.len.checked_sub(1)?; let c = std::mem::take(&mut self.calls[self.len as usize]); self.apart &= !(1 << self.len); Some((c, self)) }
    /// The same, if what runs now surely runs for that call.
    pub fn now(self) -> Option<(u32, Self)> { self.out().filter(|o| self.apart >> o.1.len & 1 == 0) }
    fn part(mut self) -> Self { if self.len > 0 { self.apart |= 1 << (self.len - 1); } self }
}
/// How many weak guesses a path can rest on: that a call by name is of some
/// function, that a call keeps what it is given in its object, that what one
/// method leaves in the object another one finds. On the measured programs
/// (`tests/measure.rs`) a second one finds nothing more.
pub(crate) const WEAK: Limit = Limit::new("data_guesses", 1, "Weak guesses that one data path can rest on, such as that a call by name runs some method of that name.").within(0, 200);
/// And how many calls of code that nobody knows, which may give back what they
/// are given or not.
pub(crate) const BLIND: Limit = Limit::new("data_unknown_calls", 4, "Calls of unknown code on one data path, which may give back what they are given or not.").within(0, 200);
/// A value at a place, inside an object under some names.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct State { pub file: u32, pub place: u32, pub held: Held, pub through: Through, /// Weak guesses so far.
    pub weak: u8, /// Calls of unknown code so far.
    pub blind: u8, /// Facts of the function here that cannot hold for it.
    pub not: u64, /// What a caller must have given for it to get here, by its number, or
    /// `NONE`. See `Want`.
    pub want: u32 }
impl State {
    fn new(file: u32, place: u32, held: Held) -> State { State { file, place, held, through: Through::default(), weak: 0, blind: 0, not: 0, want: NONE } }
    /// The value is what is at the place, not something in it.
    pub fn is_whole(&self) -> bool { self.held.names().is_empty() && !self.held.open() }
    /// Got here without a weak guess.
    pub fn is_sound(&self) -> bool { self.weak == 0 && self.blind == 0 }
}
/// What is held after a step, the facts that cannot hold, what is asked.
type Kind = (Held, u64, Option<Ask>);
/// A step inside a file, made small: millions of them are kept.
#[derive(Clone, Copy)]
pub(crate) struct Near { place: u32, kind: u32, how: How, certain: bool, apart: bool }
#[derive(Default)]
pub(crate) struct Book { /// Facts of a function that a call and the one before it rule out.
    pub ruled_out: FxHashMap<(u32, u32, u32, u32), u64>, /// What else is told by the calls that led somewhere.
    pub told: Told, /// Steps inside a file, by place, what is held and what cannot hold. More
    /// than half of them are taken again, for another caller.
    inside: FxHashMap<(u32, u32, Held, u64), Rc<[Near]>>, kept: usize, /// What steps have in common, and its number: there are few of these.
    kinds: Vec<Kind>, kind_ids: FxHashMap<Kind, u32>, /// Where each step goes on: the search and the paths that are shown go
    /// the same ways.
    next: FxHashMap<u32, Arc<[(u32, bool)]>>, spots: FxHashMap<(u32, u32), u32>, states: FxHashMap<u32, State>, /// How many there were when this search began, and if it found too many.
    takes: FxHashMap<u32, Arc<[(u32, bool)]>>, before: usize, full: bool, /// Some code that a search starts from is not followed.
    unread: bool, /// By place and object, the guesses it took to get there.
    ids: FxHashMap<State, u32>, /// Each step: its number, the guesses, and the next one that differs
    /// from it only by these.
    steps: Vec<(u32, (u8, u8), u32)>, calls: Vec<(u32, u32)>, call_ids: FxHashMap<(u32, u32), u32>, names: Vec<String>, name_ids: FxHashMap<String, u32> }
/// More steps than this are not worth waiting for.
pub(crate) const MOST: Limit = Limit::new("data_steps", 200_000, "Steps that are looked at for the data paths from one start, the surest first; the answer says so if there are more.").within(1, 1_000_000_000);
pub(crate) const ALL: Limit = Limit::new("data_steps_all", 2_000_000, "Steps that one question about data paths looks at, whatever it starts from; the answer says so if there are more.").within(1, 4_000_000_000);
pub(crate) const KEPT: Limit = Limit::new("data_steps_kept", 4_000_000, "Steps inside files that one question about data paths remembers, each 12 bytes; others are worked out again.").within(0, 10_000_000_000);
pub(crate) struct Walk<'a> { pub s: &'a Setting<'a>, pub files: Rc<Files>, pub book: RefCell<Book>, /// So far, while it is being found out.
    pub stored: RefCell<Arc<Stored>>, ready: OnceLock<()>, /// By position in `steps`; empty between uses.
    have: RefCell<Vec<u32>>,
    /// See `WEAK`, `BLIND`, `MOST` and `KEPT`.
    weak: u8, blind: u8, most: usize, all: usize, keep: usize, pub calls: u8, pub whole: Held }
impl Search for Walk<'_> {
    fn begin(&self) { let mut b = self.book.borrow_mut(); (b.before, b.full) = (b.states.len(), false); }
    fn gave_up(&self) -> bool { self.book.borrow().full }
}
/// Whether data is followed at all in the files that searches start from.
struct Unread<'a>(Rc<Walk<'a>>);
impl Search for Unread<'_> {
    fn begin(&self) { self.0.book.borrow_mut().unread = false; }
    fn gave_up(&self) -> bool { self.0.book.borrow().unread }
}
impl<'a> Walk<'a> {
    fn new(s: &'a Setting<'a>, files: Rc<Files>) -> Self { let l = |l| s.cx.limit(l); Walk { s, files, book: Default::default(), stored: Default::default(), have: Default::default(), ready: OnceLock::new(), weak: l(&WEAK) as u8, blind: l(&BLIND) as u8, most: l(&MOST), all: l(&ALL), keep: l(&KEPT), calls: l(&CALLS) as u8, whole: Held::whole(l(&NAMES)) } }
    /// The value at a place, before anything is done to it.
    pub fn start(&self, file: u32, place: u32) -> State { State::new(file, place, self.whole) }
    pub fn file(&self, f: u32) -> Option<Arc<File>> { self.files.get(self.s, f) }
    fn state(&self, i: u32) -> Option<State> { self.book.borrow_mut().states.get(&i).copied() }
    fn guesses(&self, i: u32) -> u32 { self.state(i).map_or(0, |x| x.weak as u32 + x.blind as u32) }
    fn spot(&self, file: u32, place: u32) -> u32 { *self.book.borrow_mut().spots.entry((file, place)).or_insert_with(|| self.s.make_step("value", None)) }
    fn step(&self, f: &File, x: State) -> Option<u32> { let n = self.nth(f, x, true)?; Some(self.book.borrow().steps[n as usize].0) }
    /// The same, as a position in `steps`. The first of a search is always
    /// there.
    fn nth(&self, f: &File, x: State, first: bool) -> Option<u32> {
        if x.weak > self.weak || x.blind > self.blind { return None; }
        let mut b = self.book.borrow_mut();
        let (alike, now) = (State { weak: 0, blind: 0, ..x }, (x.weak, x.blind));
        let old = b.ids.get(&alike).copied();
        let (mut at, mut last, mut fewer) = (old.unwrap_or(NONE), NONE, NONE);
        while at != NONE {
            let (_, g, next) = b.steps[at as usize];
            if g == now { return Some(at); }
            // With fewer guesses it gets at least as far.
            if fewer == NONE && g.0 <= now.0 && g.1 <= now.1 { fewer = at; }
            (last, at) = (at, next);
        }
        if fewer != NONE { return Some(fewer); }
        if !first && (b.states.len() - b.before >= self.most || b.states.len() >= self.all) {
            let (n, l) = if b.states.len() >= self.all { (self.all, ALL) } else { (self.most, MOST) };
            if !std::mem::replace(&mut b.full, true) { self.s.note(format!("A search for data paths stopped after {n} steps, the surest ones first, so others may be missing. Start from less code to go further, or raise `{}` under [limits].", l.name)); }
            return None;
        }
        let span = f.flow.place(x.place).span;
        let i = self.s.make_step("data step", (span.start != NONE).then(|| (x.file, span, f.src.clone())));
        let n = b.steps.len() as u32;
        b.steps.push((i, now, NONE));
        if last == NONE { b.ids.insert(alike, n); } else { b.steps[last as usize].2 = n; }
        b.states.insert(i, x);
        Some(n)
    }
    /// The same names in another file.
    pub fn moved(&self, held: Held, from: &File, to: &File) -> Held {
        if held.names().is_empty() || std::ptr::eq(from, to) && !held.names().iter().any(|n| Held::said_by(*n).is_some()) { return held.anew(); }
        held.with(&held.names().iter().map(|n| self.name(*n, from, to)).collect::<Vec<_>>(), held.open())
    }
    fn name(&self, n: u32, from: &File, to: &File) -> u32 {
        if n == ANY { return ANY; }
        self.name_in(&self.text(n, from), to)
    }
    pub fn text(&self, n: u32, f: &File) -> String { match Held::theirs(n) { Some(i) => self.book.borrow_mut().names[i as usize].clone(), None => f.flow.name(n).to_string() } }
    pub fn name_in(&self, t: &str, to: &File) -> u32 {
        if let Some(n) = to.named(t) { return n; }
        let mut b = self.book.borrow_mut();
        let i = match b.name_ids.get(t) { Some(i) => *i, None => { let i = b.names.len() as u32; b.names.push(t.into()); b.name_ids.insert(t.into(), i); i } };
        Held::foreign(i, t)
    }
    /// The file and the call that a number stands for.
    pub fn site(&self, call: u32) -> (u32, u32) { self.book.borrow_mut().calls[call as usize] }
    pub fn call(&self, file: u32, call: u32) -> u32 {
        let mut b = self.book.borrow_mut();
        let next = b.calls.len() as u32;
        let i = *b.call_ids.entry((file, call)).or_insert(next);
        if i == next { b.calls.push((file, call)); }
        i
    }
    /// A function of the graph in the flow of its file.
    pub fn function(&self, node: u32) -> Option<(u32, Arc<File>, u32)> { let (file, _) = self.s.at(node)?; let f = self.file(file)?; let k = *f.of.get(&node)?; Some((file, f, k)) }
    /// Every call of a function: file, position in its calls, if certain.
    fn callers(&self, node: u32) -> Vec<(u32, Arc<File>, u32, bool)> {
        let g = &self.s.graph;
        let mut out: Vec<(u32, Arc<File>, u32, bool)> = vec![];
        // A constructor is called by the name of its class.
        let class = (SymbolKind::parse(g.at(node as usize).sub()) == Some(SymbolKind::Constructor)).then(|| g.inc(node as usize).filter(|(e, _)| e.kind == EdgeKind::Contains).find_map(|(e, _)| g.idx(e.src()))).flatten();
        // One that runs in place of another is called by the name of that.
        let others: Vec<usize> = self.s.cx.dispatch().map_or(vec![], |v| v.above(node as usize).collect());
        for (e, _) in g.inc(node as usize).chain(class.into_iter().flat_map(|c| g.inc(c))).chain(others.iter().flat_map(|o| g.inc(*o))) {
            if e.kind != EdgeKind::Calls { continue; }
            let Some(file) = self.s.around.file(e.path()) else { continue };
            if let Some(f) = self.file(file) && let Some(c) = f.called_at.get(&e.end).copied() && f.targets[c as usize].0.iter().any(|t| t.0 == node) && !out.iter().any(|o| o.0 == file && o.2 == c) {
                let sure = f.targets[c as usize].0.contains(&(node, true));
                out.push((file, f, c, sure));
            }
        }
        // `super(…)` and `cls(…)` are in the class or in one below it.
        let mut below: Vec<usize> = class.into_iter().collect();
        for i in 0.. {
            let Some(c) = below.get(i).copied() else { break };
            for (e, _) in g.inc(c) { if e.kind == EdgeKind::Extends && let Some(t) = g.idx(e.src()) && !below.contains(&t) { below.push(t); } }
        }
        let mut files: Vec<u32> = below.into_iter().filter_map(|c| Some(self.s.at(c as u32)?.0)).collect();
        files.sort_unstable();
        files.dedup();
        for file in files {
            let Some(f) = self.file(file) else { continue };
            for c in &f.unnamed {
                let Some(t) = f.targets[*c as usize].0.iter().find(|t| t.0 == node) else { continue };
                if !out.iter().any(|o| o.0 == file && o.2 == *c) { out.push((file, f.clone(), *c, t.1)); }
            }
        }
        out
    }
    /// Functions that the code at a place names.
    fn named(&self, file: u32, f: &File, place: u32) -> Vec<(u32, bool)> {
        let g = &self.s.graph;
        self.s.uses_ending(file, f.flow.place(place).span.end).into_iter().filter(|e| e.kind.is_use()).filter_map(|e| Some((g.idx(e.dst()).filter(|t| callable(&g.at(*t)))? as u32, e.confidence() > Confidence::Heuristic))).collect()
    }
    /// Places that name a function without calling it, each with that function.
    pub fn mentions(&self, file: u32, f: &File) -> Vec<(u32, (u32, u32))> {
        let called = |e: u32| f.called_at.get(&e).is_some_and(|c| !f.targets[*c as usize].0.is_empty());
        let mut out = vec![];
        for (p, place) in f.flow.places() {
            // `@route` ends like the name in it, but is what the call gives back.
            if called(place.span.end) || f.call_of.contains_key(&p) { continue; }
            for (n, _) in self.named(file, f, p).into_iter().filter(|n| n.1) { if let Some((to, _, k)) = self.function(n) { out.push((p, (to, k))); } }
        }
        out
    }
    /// The code that a thing is.
    fn code(&self, i: u32) -> Option<(u32, Arc<File>, Span)> { let (file, span) = self.s.at(i)?; Some((file, self.file(file)?, span)) }
    fn is_function(&self, i: u32) -> bool { self.s.node(i).is_some_and(|n| callable(&n)) }

    /// A path from a function starts with what it gives back.
    fn enter(&self, i: u32) -> Vec<(u32, bool)> {
        if self.s.at(i).is_some_and(|(file, _)| self.file(file).is_none()) { self.book.borrow_mut().unread = true; }
        let start = |file: u32, f: &File, place: u32| self.step(f, self.start(file, place));
        if self.is_function(i) {
            let Some((file, f, k)) = self.function(i) else { return vec![] };
            return f.flow.functions[k as usize].results.iter().filter_map(|(p, sure)| Some((start(file, &f, *p)?, *sure))).collect();
        }
        let Some((file, f, span)) = self.code(i) else { return vec![] };
        f.flow.places_at(span).into_iter().filter_map(|p| Some((start(file, &f, p)?, true))).collect()
    }
    /// A path to a function or a call ends in what it is given, one to other
    /// code in the value of this. That a name in it holds the value somewhere
    /// is not enough: `q.a` does not use what is in `q.b`.
    fn takes(&self, i: u32) -> Arc<[(u32, bool)]> {
        // Asked again for each start.
        if let Some(v) = self.book.borrow().takes.get(&i) { return v.clone(); }
        let v: Arc<[_]> = self.takes_new(i).into();
        self.book.borrow_mut().takes.insert(i, v.clone());
        v
    }
    fn takes_new(&self, i: u32) -> Vec<(u32, bool)> {
        if self.is_function(i) {
            let Some((file, f, k)) = self.function(i) else { return vec![] };
            return f.flow.functions[k as usize].parameters.iter().filter(|p| p.place != NONE && p.position != Position::Receiver).map(|p| (self.spot(file, p.place), true)).collect();
        }
        let Some((file, f, span)) = self.code(i) else { return vec![] };
        let mut at = f.flow.places_at(span);
        // Code without a value of its own, such as a statement: the largest
        // parts that have one.
        let of = |p: u32| f.flow.place(p).span;
        let most: Vec<Span> = at.iter().map(|p| of(*p)).filter(|s| !at.iter().any(|q| of(*q) != *s && of(*q).contains(s))).collect();
        at.retain(|p| most.contains(&of(*p)));
        let calls: Vec<Span> = f.flow.calls.iter().map(|c| c.call).filter(|c| at.iter().any(|p| of(*p) == *c)).collect();
        at.extend(f.flow.arguments.iter().filter(|a| calls.contains(&a.call)).map(|a| a.place));
        at.into_iter().map(|p| (self.spot(file, p), true)).collect()
    }
    /// What a path must not touch: everything in the code; of a function also
    /// its calls, in case what it does is only guessed.
    fn covers(&self, i: u32) -> Vec<(u32, bool)> {
        let Some((file, f, span)) = self.code(i) else { return vec![] };
        let mut out: Vec<(u32, bool)> = f.flow.places_in(span).into_iter().map(|p| (self.spot(file, p), true)).collect();
        if self.is_function(i) { out.extend(self.callers(i).into_iter().map(|(file, f, c, sure)| (self.spot(file, f.flow.calls[c as usize].place), sure))); }
        out
    }

    fn next(&self, i: u32) -> Arc<[(u32, bool)]> {
        if let Some(v) = self.book.borrow_mut().next.get(&i) { return v.clone(); }
        // No step that is new would be taken any more.
        if self.gave_up() { return Arc::new([]); }
        let Some(x) = self.state(i) else { return Arc::new([]) };
        self.ready.get_or_init(|| {
            // Every file has a say in it, also when it is known already.
            self.files.every(self.s);
            // By a walk of its own, so that this one goes the same way whether
            // it was known or not.
            let find = || Stored::find(&Walk::new(self.s, self.files.clone()));
            let _step = self.s.cx.progress.step("find which functions are stored where", 0);
            let kept = &self.files.project.stored;
            let found = kept.get().filter(|_| self.files.settled()).cloned().unwrap_or_else(find);
            // Work that was stopped is not worth keeping.
            if self.files.settled() && !self.s.cx.progress.over() { let _ = kept.set(found.clone()); }
            *self.stored.borrow_mut() = found;
        });
        let mut out: Vec<(u32, bool)> = vec![];
        // Where each is in `out`: one object can lead to thousands of places.
        let mut have = std::mem::take(&mut *self.have.borrow_mut());
        self.onward(x, &mut |f, x, sure| if let Some(n) = self.nth(f, x, false) {
            if have.len() <= n as usize { have.resize(n as usize + 1024, NONE); }
            let at = &mut have[n as usize];
            if *at == NONE { *at = out.len() as u32; out.push((n, sure)); } else { out[*at as usize].1 |= sure; }
        });
        let out: Arc<[_]> = { let b = self.book.borrow(); out.into_iter().map(|(n, sure)| { have[n as usize] = NONE; (b.steps[n as usize].0, sure) }).collect() };
        *self.have.borrow_mut() = have;
        // Some may be missing for this search, but not for the next one.
        if !self.gave_up() { self.book.borrow_mut().next.insert(i, out.clone()); }
        out
    }
    /// The steps from here that rest on a guess: what a call of unknown code
    /// does, which function a name means, which item of an object is read.
    fn guessed(&self, i: u32) -> Vec<(u32, bool)> {
        let Some(x) = self.state(i) else { return vec![] };
        let Some(f) = self.file(x.file) else { return vec![] };
        let some = x.held.names().first().is_some_and(|n| *n == ANY || Held::said_by(*n).is_some());
        self.next(i).iter().filter(|(n, sure)| !sure && self.state(*n).is_some_and(|y| y.weak > x.weak || y.blind > x.blind || y.held.names().len() < x.held.names().len() && (some || y.file == x.file && f.flow.takes_any(x.place, y.place)))).copied().collect()
    }
    /// What is known of stored functions by now. It is not locked afterwards:
    /// who follows one step often asks again within the next.
    pub fn known(&self) -> Arc<Stored> { let k = self.stored.borrow(); k.clone() }
    /// What the call may run that it finds in a variable.
    pub fn runs(&self, file: u32, call: u32) -> Vec<Run> { self.known().runs((file, call)).to_vec() }
    /// The object and the arguments that a function has before it is called.
    pub fn ready_with(&self, r: &Run) -> Vec<(Id, Position)> {
        let mut out: Vec<(Id, Position)> = r.object.map(|o| (o, Position::Receiver)).into_iter().collect();
        let mut first = 0;
        for (file, c) in self.known().bound(r) {
            let Some(f) = self.file(file) else { continue };
            out.extend(f.bound[&c].given.iter().map(|(p, at)| ((file, *p), match at { Position::At(i) => Position::At(i + first), at => at.clone() })));
            first += f.bound[&c].first;
        }
        out
    }
    /// An argument of a call, by where it comes in to a function that has some
    /// already.
    fn after(&self, r: &Run, at: &Position) -> Option<Position> {
        let first: u32 = self.known().bound(r).into_iter().filter_map(|(file, c)| Some(self.file(file)?.bound[&c].first)).sum();
        Some(match at { Position::Receiver if r.object.is_some() => return None, Position::At(i) => Position::At(i + first), Position::Spread(Some(i)) => Position::Spread(Some(i + first)), at => at.clone() })
    }
    /// Every call of a function that is known.
    pub fn calls_of(&self, file: u32, f: &File, k: u32) -> Vec<(u32, u32)> {
        let mut out: Vec<(u32, u32)> = f.node[k as usize].map_or(vec![], |n| self.callers(n)).into_iter().map(|c| (c.0, c.2)).collect();
        out.extend(self.known().by((file, k)));
        out
    }
    /// The calls that get what is here, and the functions that give it back.
    pub fn given_to(&self, x: State, calls: &mut Vec<(u32, u32)>, functions: &mut Vec<(u32, u32)>) {
        let Some(f) = self.file(x.file) else { return };
        calls.extend(f.arguments.get(&x.place).into_iter().flatten().filter_map(|a| Some((x.file, f.site(f.flow.arguments[*a as usize].call)?))));
        functions.extend(f.results.get(&x.place).into_iter().flatten().map(|r| (x.file, r.0)));
    }
    /// Every step inside the file.
    pub fn inside(&self, x: State, f: &File) -> impl Iterator<Item = Onward> + '_ {
        let v = self.near(x, f);
        (0..v.len()).map(move |i| { let n = v[i]; let (held, not, ask) = self.book.borrow().kinds[n.kind as usize]; Onward { place: n.place, held, how: n.how, certain: n.certain, not, apart: n.apart, ask } })
    }
    fn near(&self, x: State, f: &File) -> Rc<[Near]> {
        let key = (x.file, x.place, x.held, x.not);
        if let Some(v) = self.book.borrow().inside.get(&key) { return v.clone(); }
        let v = self.look(x, f, &mut Been::default());
        let mut b = self.book.borrow_mut();
        let b = &mut *b;
        // Mostly it is the same one many times in a row.
        let mut last: Option<(Kind, u32)> = None;
        let v: Rc<[Near]> = v.into_iter().map(|o| {
            let kind = (o.held, o.not, o.ask);
            let id = match last { Some((k, id)) if k == kind => id, _ => *b.kind_ids.entry(kind).or_insert_with(|| { b.kinds.push(kind); b.kinds.len() as u32 - 1 }) };
            last = Some((kind, id));
            Near { place: o.place, kind: id, how: o.how, certain: o.certain, apart: o.apart }
        }).collect();
        if b.kept + v.len() <= self.keep { b.kept += v.len() + 1; b.inside.insert(key, v.clone()); }
        v
    }
    fn look(&self, x: State, f: &File, been: &mut Been) -> Vec<Onward> {
        // What a call may run is a better guess than that it gives back what it
        // gets, also where that is a function kept somewhere.
        let better = |a, b| f.settled(a, b) || f.goes_into(a, b).is_some_and(|c| self.known().only((x.file, c)));
        f.flow.onward(x.place, x.held, x.not, &|p, h| f.stops_at(p, h), &better, been)
    }
    /// Every step from here.
    pub fn onward(&self, mut x: State, go: &mut dyn FnMut(&File, State, bool)) {
        let Some(f) = self.file(x.file) else { return };
        x.not |= f.flow.fits(x.place, 0).unwrap_or(0) | self.ruled_out(x.through, x.file, &f, f.flow.owner(x.place));
        // Another function has facts of its own, and so has a later run of
        // this one.
        let (here, ruled) = (f.flow.owner(x.place), self.ruled_out(x.through, x.file, &f, f.flow.owner(x.place)));
        let go = &mut |to: &File, mut y: State, sure: bool| {
            let k = to.flow.owner(y.place);
            if (y.file, y.through) == (x.file, x.through) && k == here { y.not |= ruled; } else { y.not = self.ruled_out(y.through, y.file, to, k); }
            if let Some(not) = to.flow.fits(y.place, y.not) { go(to, State { not, ..y }, sure); }
        };
        let (way, from, stored) = (x.through, x.place, self.known());
        let (mut todo, mut been) = (vec![], FxHashSet::default());
        // Hundreds of joints can all lead to each other, as where many
        // functions share one object: what one of them told is known by then.
        let mut ways: FxHashMap<_, Been> = FxHashMap::default();
        let mut next = Some((x, true, self.inside(x, &f).collect::<Vec<_>>()));
        while let Some((x, sure, steps)) = next.take() { for o in steps {
            if o.how == How::Asked { continue; }
            // By the key that is given it surely runs one that is known.
            if o.how == How::Call && let Some(c) = f.goes_into(x.place, o.place) && stored.runs((x.file, c)).iter().any(|r| stored.want(r).is_some_and(|w| self.is_met(w, way) == Some(true))) { continue; }
            // The most common by far: code in the same function run.
            if o.ask.is_none() && !f.stops_at(o.place, &o.held) && !o.held.names().iter().any(|n| Held::said_by(*n).is_some()) {
                go(&f, State { place: o.place, held: o.held, not: o.not, through: if o.apart { x.through.part() } else { x.through }, want: if o.apart { NONE } else { x.want }, blind: x.blind + matches!(o.how, How::Call | How::AliasCall) as u8, ..x }, sure && o.certain);
                continue;
            }
            let (name, over) = (|n: u32| self.said(n, x.file, &f, way, x.want), f.may_go(o.place, &o.held));
            let mut want = if o.apart { NONE } else { x.want };
            if let Some(a) = o.ask {
                let n = name(Held::by(a.place));
                if n != ANY && (n == a.name) != a.is { continue; }
                if n == ANY && a.is && want == NONE { want = self.want(x.file, &f, a.place, way, a.name); }
            }
            let held = if o.held.names().iter().any(|n| Held::said_by(*n).is_some()) { o.held.with(&o.held.names().iter().map(|n| name(*n)).collect::<Vec<_>>(), o.held.open()) } else { o.held };
            if over && self.replaced((x.file, &f), o.place, held, way) { continue; }
            let (y, sure) = (State { place: o.place, held, not: o.not, want, through: if o.apart { x.through.part() } else { x.through }, blind: x.blind + matches!(o.how, How::Call | How::AliasCall) as u8, ..x }, sure && o.certain);
            let (left, bare) = (f.left.get(&o.place), f.flow.place(o.place).span.start == NONE);
            if !bare && left.is_none() { go(&f, y, sure); continue; }
            for (k, came) in left.into_iter().flatten() {
                // What came in this way is not news to whoever gave it.
                if *came == from || o.held.names().is_empty() { continue; }
                self.leave(&f, *k, State { place: from, ..y }, sure, *came, go);
            }
            if bare && (over || f.shares.contains_key(&o.place)) && been.insert((y, sure)) { self.elsewhere(&f, y, go); todo.push((y, sure)); }
        }
            next = todo.pop().map(|(x, sure): (State, bool)| { (x, sure, self.look(x, &f, ways.entry((x.through, x.want, x.weak, x.blind, sure)).or_default())) });
        }
        for a in f.arguments.get(&x.place).into_iter().flatten() {
            let a = &f.flow.arguments[*a as usize];
            let Some(c) = f.site(a.call).map(|c| c as usize) else { continue };
            let call = self.call(x.file, c as u32);
            let (targets, all) = &f.targets[c];
            let runs = self.runs(x.file, c as u32);
            let alone = runs.is_empty();
            let one = self.runs_for((x.file, &f), c as u32, way);
            let direct = targets.iter().filter(|t| one.is_none_or(|o| o == t.0)).filter_map(|(t, sure)| Some((self.function(*t)?, *sure && alone, (!*sure && one.is_none()) as u8, a.position.clone())));
            let found = runs.into_iter().filter(|r| stored.want(r).is_none_or(|w| self.is_met(w, way) != Some(false))).filter_map(|r| { let (file, k) = r.function; Some(((file, self.file(file)?, k), false, 0, self.after(&r, &a.position)?)) });
            for ((file, to, k), sure, guess, at) in direct.chain(found) {
                let held = self.moved(x.held, &f, &to);
                // Where it came from matters only if it can come out again.
                let shut = { let k = &to.flow.functions[k as usize]; k.results.is_empty() && k.left.is_empty() };
                let through = if shut { Through::default() } else { x.through.into(call, self.calls) };
                for (place, held, exact) in self.given(&to, k, &at, held) { go(&to, State { file, place, held, through, weak: x.weak + guess, not: 0, ..x }, sure && *all && exact); }
            }
        }
        for ((file, c), (of, k), at) in stored.enters((x.file, x.place)) {
            let Some(to) = self.file(*of) else { continue };
            for (place, held, _) in self.given(&to, *k, at, self.moved(x.held, &f, &to)) { go(&to, State { file: *of, place, held, through: x.through.into(self.call(*file, *c), self.calls), not: 0, want: NONE, ..x }, false); }
        }
        for m in f.moves.get(&x.place).into_iter().flatten() {
            let Some((held, sure)) = m.held(x.held, &f, &|n| self.said(n, x.file, &f, way, x.want)) else { continue };
            match m.to {
                To::Place(place) => {
                    let want = if x.want == NONE && let Some((key, name)) = m.asks(x.held) { self.want(x.file, &f, key, way, name) } else { x.want };
                    go(&f, State { place, held, want, ..x }, sure);
                }
                To::Enters { site, given, nth } => for (t, s) in self.named(x.file, &f, given) {
                    let Some((file, to, k)) = self.function(t) else { continue };
                    let Some(p) = to.flow.functions[k as usize].parameters.iter().find(|p| p.place != NONE && p.position == Position::At(nth - 1)) else { continue };
                    go(&to, State { file, place: p.place, held: self.moved(held, &f, &to), through: x.through.into(self.call(x.file, site), self.calls), weak: x.weak + !s as u8, not: 0, ..x }, sure && s);
                },
            }
        }
        for a in f.arguments.get(&x.place).into_iter().flatten() {
            // An unknown call may keep it in the object that it is made on,
            // as the variable there has it.
            let Some(c) = f.site(f.flow.arguments[*a as usize].call) else { continue };
            if f.targets[c as usize].1 || f.modelled.contains(&c) || !self.runs(x.file, c).is_empty() { continue; }
            for t in f.touches.get(&f.flow.calls[c as usize].place).into_iter().flatten().map(|t| &f.flow.touches[*t as usize]).filter(|t| t.receiver && t.exact && t.given != x.place) { go(&f, State { place: t.to, held: x.held.with(&t.path, true), weak: x.weak + 1, ..x }, false); }
        }
        for (k, sure) in f.results.get(&x.place).into_iter().flatten() { self.back(&f, *k, x, *sure, go); }
        self.elsewhere(&f, x, go);
    }
    /// The places where an argument comes in, and if it surely does.
    pub fn given(&self, f: &File, k: u32, at: &Position, held: Held) -> Vec<(u32, Held, bool)> {
        let to = &f.flow.functions[k as usize];
        let ordinary = || to.parameters.iter().filter(|p| p.place != NONE && p.position != Position::Receiver);
        // What has no parameter of its own is in the rest, under its number
        // there or its name.
        let rest = |n: &str, of: Position| {
            let Some(p) = ordinary().find(|p| p.position == of) else { return vec![] };
            let mut v = vec![self.name_in(n, f)];
            v.extend(held.names());
            let held = held.with(&v, held.open());
            vec![(p.place, held, false)]
        };
        match at {
            Position::Receiver => { let p = to.parameters.iter().find(|p| p.position == Position::Receiver && p.place != NONE).map_or(to.this, |p| p.place); if p == NONE { vec![] } else { vec![(p, held, true)] } }
            Position::At(i) => match ordinary().find(|p| p.position == Position::At(*i)) { Some(p) => vec![(p.place, held, true)], None => rest(&(*i as usize).saturating_sub(ordinary().filter(|p| matches!(p.position, Position::At(_))).count()).to_string(), Position::Rest) },
            Position::Named(n) => match ordinary().find(|p| p.position == Position::Named(n.clone()) || f.text(f.flow.place(p.place).span) == n) { Some(p) => vec![(p.place, held, true)], None => rest(n, Position::NamesLeft) },
            Position::Spread(first) => {
                let one = held.names().get(1..).map_or(held, |v| held.with(v, held.open()));
                let name = held.names().first().filter(|n| **n != ANY).map(|n| self.text(*n, f));
                let at = match (name.as_deref().map(|n| (n, n.parse::<u32>())), first) {
                    (Some((_, Ok(i))), Some(first)) => Position::At(first + i),
                    (Some((n, Err(_))), _) => Position::Named(n.into()),
                    // Which one it is, is not known.
                    _ => return ordinary().map(|p| (p.place, if matches!(p.position, Position::Rest | Position::NamesLeft) { held } else { one }, false)).collect(),
                };
                self.given(f, k, &at, one).into_iter().map(|g| (g.0, g.1, false)).collect()
            }
            // It comes after such a list.
            Position::Rest | Position::NamesLeft => ordinary().filter(|p| p.position != Position::NamesLeft).map(|p| (p.place, if p.position == Position::Rest { held.with(&[&[ANY], held.names()].concat(), held.open()) } else { held }, false)).collect(),
        }
    }
    /// To the call that this came from, or to every call there is.
    fn back(&self, f: &File, k: u32, x: State, sure: bool, go: &mut dyn FnMut(&File, State, bool)) {
        if let Some((c, through)) = x.through.out() {
            let (file, c) = self.book.borrow_mut().calls[c as usize];
            let Some(to) = self.file(file) else { return };
            let Some(want) = self.meets(x.want, (x.file, f, k), (file, c)) else { return };
            let x = State { want, ..x };
            // A call that was told to call this one.
            if let Some(n) = f.node[k as usize] { for (given, m) in to.returns.get(&c).into_iter().flatten() {
                if let (To::Place(place), Some((_, s))) = (&m.to, self.named(file, &to, *given).into_iter().find(|t| t.0 == n)) { let Some((held, fits)) = m.held(self.moved(x.held, f, &to), &to, &|n| self.said(n, file, &to, through, x.want)) else { return }; return go(&to, State { file, place: *place, held, through, not: 0, ..x }, sure && s && fits); }
            } }
            if self.runs(file, c).iter().any(|r| r.function == (x.file, k)) { return go(&to, State { file, place: to.flow.calls[c as usize].place, held: self.moved(x.held, f, &to), through, not: 0, ..x }, false); }
            // Another function of the file, around this one, may have been called.
            if f.node[k as usize].is_some_and(|n| to.targets[c as usize].0.iter().any(|t| t.0 == n)) { return go(&to, State { file, place: to.flow.calls[c as usize].place, held: self.moved(x.held, f, &to), through, not: 0, ..x }, sure); }
        }
        for (file, c) in self.known().by((x.file, k)) {
            let Some(to) = self.file(*file) else { continue };
            let Some(want) = self.meets(x.want, (x.file, f, k), (*file, *c)) else { continue };
            go(&to, State { file: *file, place: to.flow.calls[*c as usize].place, held: self.moved(x.held, f, &to), through: Through::default(), not: 0, want, ..x }, false);
        }
        let Some(n) = f.node[k as usize] else { return };
        for (file, to, c, s) in self.callers(n) { let Some(want) = self.meets(x.want, (x.file, f, k), (file, c)) else { continue }; go(&to, State { file, place: to.flow.calls[c as usize].place, held: self.moved(x.held, f, &to), through: Through::default(), weak: x.weak + !s as u8, not: 0, want, ..x }, sure && s && self.runs(file, c).is_empty() && !x.through.lost && x.through.len == 0); }
    }
    /// It is now in an object that the function was given.
    fn leave(&self, f: &File, k: u32, x: State, sure: bool, came: u32, go: &mut dyn FnMut(&File, State, bool)) {
        let g = &self.s.graph;
        let node = f.node[k as usize];
        let here = &f.flow.functions[k as usize];
        // Its own fields are those of a copy.
        if here.copies.contains(&came) && x.held.names().len() == 1 && !x.held.open() && x.held.names()[0] != ANY && !f.text_of(x.held.names()[0]).bytes().all(|b| b.is_ascii_digit()) { return; }
        let this = came == here.this || here.parameters.iter().any(|p| p.place == came && p.position == Position::Receiver);
        if this && node.is_some_and(|n| SymbolKind::parse(g.at(n as usize).sub()) == Some(SymbolKind::Constructor)) {
            let (mut some, mut lost) = (false, false);
            self.back(f, k, x, sure, &mut |to, y, sure| { some = true; lost |= !self.in_sight(y.file, y.place); go(to, y, sure) });
            if some && !lost { return; }
        } else {
            // The caller finds it in what it gave.
            let (mut some, mut lost) = (false, false);
            self.back(f, k, x, sure, &mut |to, y, _| {
                let Some(c) = to.call_of.get(&y.place) else { lost = true; return };
                let call = to.flow.calls[*c as usize].call;
                let mut kept = false;
                // Only the variables that were given: that it shows in every
                // object that may be the same leads anywhere.
                for t in to.touches.get(&y.place).into_iter().flatten().map(|t| &to.flow.touches[*t as usize]).filter(|t| t.exact) {
                    let gave = to.arguments.get(&t.given).into_iter().flatten().map(|a| &to.flow.arguments[*a as usize]).any(|a| a.call == call && self.given(f, k, &a.position, self.whole).iter().any(|g| g.0 == came));
                    if !gave { continue; }
                    let Some(rest) = within(&y.held, &t.inside) else { continue };
                    kept = true;
                    let held = y.held.with(&t.path.iter().chain(rest).copied().collect::<Vec<_>>(), y.held.open());
                    go(to, State { place: t.to, held, not: 0, ..y }, false);
                }
                // Or in what the function had before, wherever that is read
                // later.
                for r in self.runs(y.file, *c).iter().filter(|r| r.function == (x.file, k)) { for ((file, p), at) in self.ready_with(r) {
                    let Some(of) = self.file(file).filter(|_| self.given(f, k, &at, self.whole).iter().any(|g| g.0 == came)) else { continue };
                    let held = self.moved(y.held, to, &of);
                    for place in of.flow.read_again(p) { kept = true; go(&of, State { file, place, held, through: Through { lost: true, ..Default::default() }, not: 0, want: NONE, ..y }, false); }
                } }
                // `make().with(a).with(b)`: it has no name but the one it
                // started with, if any.
                if !kept { for p in to.arguments_of(*c).filter(|a| self.given(f, k, &a.position, self.whole).iter().any(|g| g.0 == came)).map(|a| a.place) {
                    let Some(start) = self.chain_from(y.file, to, p) else { continue };
                    kept = true;
                    for t in start.into_iter().flat_map(|c| to.touches.get(&c)).flatten().map(|t| &to.flow.touches[*t as usize]).filter(|t| t.exact && t.receiver && t.inside.is_empty()) {
                        go(to, State { place: t.to, held: y.held.with(&t.path.iter().chain(y.held.names()).copied().collect::<Vec<_>>(), y.held.open()), not: 0, ..y }, false);
                    }
                } }
                lost |= !kept;
                some = true;
            });
            // Where the object goes on is known, and to that one only.
            if some && !lost { return; }
        }
        let Some(n) = node.filter(|_| this) else { return };
        // Else any other method of the type may find it there.
        for j in f.peers(n) {
            let to = &f.flow.functions[*j as usize];
            let into = to.parameters.iter().find(|p| p.position == Position::Receiver && p.place != NONE).map_or(to.this, |p| p.place);
            if into != NONE { go(f, State { place: into, held: x.held.anew(), through: Through { lost: true, ..Default::default() }, weak: x.weak + 1, not: 0, want: NONE, ..x }, false); }
        }
    }
    /// A variable of the file that others import.
    fn elsewhere(&self, f: &File, x: State, go: &mut dyn FnMut(&File, State, bool)) {
        if f.shared.is_empty() { return; }
        let span = f.flow.place(x.place).span;
        let of = f.shares.get(&x.place).map_or(&[][..], |v| v);
        for (i, v) in f.shared.iter().enumerate() {
            let here = f.flow.owner(x.place) == 0 && v.around.contains(&span) && f.text(span) == v.name;
            // Any function may have run before another file looks.
            if !here && !of.contains(&(i as u32)) { continue; }
            for (file, at, sure) in &v.uses {
                let Some(to) = self.file(*file) else { continue };
                for place in to.places_of(*at) { go(&to, State { file: *file, place, held: self.moved(x.held, f, &to), through: Through::default(), not: 0, want: NONE, ..x }, here && v.fixed && x.held.names().is_empty() && *sure); }
            }
        }
    }
}
/// The names after these, if what is held can be under them.
pub fn within<'h>(held: &'h Held, names: &[u32]) -> Option<&'h [u32]> {
    let n = held.names();
    if n.iter().zip(names).any(|(a, b)| a != b && *a != ANY && *b != ANY) || n.len() < names.len() && !held.open() { return None; }
    Some(n.get(names.len()..).unwrap_or(&[]))
}
