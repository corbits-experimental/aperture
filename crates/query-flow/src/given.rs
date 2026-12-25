//! What a call says about the function it runs, as far as that is written
//! out, there or by whoever called the caller. With `choose(Role.Viewer, x)`
//! nothing below `if (role === Role.Admin)` in `choose` runs, `get("a")`
//! finds nothing that `put("b", x)` left, `o.clear()` leaves nothing in `o`,
//! and in a method of `o` `this.name()` is that of the class `o` was made of.

use crate::data::{State, Through, Walk, within};
use crate::files::{File, class_called};
use aperture_model::Limit;
use aperture_analysis_flow::{ANY, Const, Fact, Held, NONE, Position};
use aperture_model::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::rc::Rc;
use std::sync::Arc;

/// Something in a file, for the last two calls that led there: what is told
/// does not depend on more.
type Seen = (u32, u32, u32, u32);
/// What was found out already.
#[derive(Default)]
pub struct Told { names: FxHashMap<Seen, Option<Rc<str>>>, classes: FxHashMap<Seen, Option<u32>>, replaced: FxHashMap<(Seen, Held), bool>, /// By file, joint and what is held: it is not replaced, whoever calls.
    stays: FxHashMap<(u32, u32, Held), bool>, sight: FxHashMap<(u32, u32), bool>, wants: Vec<Want>, wanted: FxHashMap<Want, u32> }
/// A path took what is under a name that a parameter says, in a function that
/// it did not come into by a call: whoever called has to have given that. In
/// `get(k) { return all[k] }` what is under `a` comes back from `get("a")`
/// only.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Want { file: u32, function: u32, /// A parameter, or a text made of some.
    at: u32, name: Arc<str> }
/// What a call gives for a parameter.
enum Given { /// The value at a place, in the function that makes the call.
    Place(u32, Arc<File>, u32, Through), /// Nothing, so it is this.
    Default(Option<Span>) }
pub(crate) const FAR: Limit = Limit::new("data_callers", 8, "Callers looked back through to tell what a parameter is: a constant, a key, or an object of one class.").within(0, 200);
pub(crate) const EFFECTS: Limit = Limit::new("replaced_steps", 2_000, "Steps looked at in a function that is called, to tell that it surely replaces what an object has; beyond, it may not.").within(1, 100_000_000);
pub(crate) const USES: Limit = Limit::new("object_uses", 200, "Places to which a new object is followed, to tell that no unknown code gets it; beyond, some may.").within(1, 100_000_000);
pub(crate) const CHAIN: Limit = Limit::new("chained_calls", 100, "Calls in one chain, as in `a.b().c()`, looked back through for the object that it starts from.").within(1, 100_000);

impl Walk<'_> {
    fn seen(&self, file: u32, what: u32, way: Through) -> Seen {
        let now = way.now();
        (file, what, now.map_or(NONE, |n| n.0), now.and_then(|n| n.1.now()).map_or(NONE, |n| n.0))
    }
    /// What the call that comes last gives for a parameter, or for the object
    /// if `p` is `NONE`.
    fn argument(&self, (file, f, k): (u32, &File, u32), p: u32, way: Through) -> Option<Given> {
        let (call, before) = way.now()?;
        let (from, c) = self.site(call);
        let by = self.file(from)?;
        let runs = self.runs(from, c);
        let named = f.node[k as usize].is_some_and(|n| by.targets[c as usize].0.iter().any(|t| t.0 == n));
        // One that has some arguments already gets others in their place.
        if by.handed.contains(&c) || !named && !runs.iter().any(|r| r.function == (file, k)) || runs.iter().any(|r| r.bound.is_some()) { return None; }
        let of = || by.arguments_of(c);
        let parameter = if p == NONE { None } else { Some(&f.flow.functions[k as usize].parameters[p as usize]) };
        let Some(parameter) = parameter.filter(|p| p.position != Position::Receiver) else {
            let p = of().find(|a| a.position == Position::Receiver)?.place;
            return Some(Given::Place(from, by, p, before));
        };
        let name = f.text(f.flow.place(parameter.place).span);
        let (mut open, mut found) = (false, None);
        for a in of().filter(|a| a.position != Position::Receiver) {
            if a.position == parameter.position || matches!(&a.position, Position::Named(n) if n == name) { found = Some(a.place); break; }
            open |= matches!(a.position, Position::Spread(_) | Position::Rest);
        }
        if let Some(p) = found { return Some(Given::Place(from, by, p, before)); }
        (!open && matches!(parameter.position, Position::At(_) | Position::Named(_))).then_some(Given::Default(parameter.default))
    }
    /// The parameter of the function that comes in at a place.
    fn parameter(&self, f: &File, k: u32, place: u32) -> Option<u32> {
        let of = &f.flow.functions[k as usize];
        if of.wrapped { return None; }
        if of.this == place { return Some(NONE); }
        of.parameters.iter().position(|q| q.place == place).map(|i| i as u32)
    }

    /// The facts of a function that cannot hold when it is entered this way.
    pub fn ruled_out(&self, way: Through, file: u32, f: &File, k: u32) -> u64 {
        let of = &f.flow.functions[k as usize];
        // What wraps a function may give it something else.
        if of.wrapped || !of.facts.iter().any(|x| x.parameter.is_some()) { return 0; }
        let Some((call, before)) = way.now() else { return 0 };
        let key = (file, k, call, before.now().map_or(NONE, |c| c.0));
        if let Some(v) = self.book.borrow().ruled_out.get(&key) { return *v; }
        let v = of.facts.iter().enumerate().filter(|(_, x)| x.parameter.is_some_and(|p| self.excluded(x, (file, f, k), p, way))).map(|(i, _)| 1 << i).sum();
        self.book.borrow_mut().ruled_out.insert(key, v);
        v
    }
    /// Does the call that comes last give this parameter a value that the
    /// fact is not true of?
    fn excluded(&self, x: &Fact, at: (u32, &File, u32), p: u32, way: Through) -> bool {
        match self.argument(at, p, way) {
            None => false,
            Some(Given::Place(file, f, place, before)) => match x.path[..] {
                [] => self.is_ruled_out(x, file, &f, place, before),
                [n] => self.object((file, &f), place, at.1.flow.name(n), before, self.s.cx.limit(&FAR)).is_some_and(|v| v.into_iter().all(|v| match v { None => x.excludes(&Const::None), Some((file, p, way)) => self.file(file).is_some_and(|f| self.is_ruled_out(x, file, &f, p, way)) })),
                _ => false,
            },
            Some(Given::Default(_)) if !x.path.is_empty() => false,
            // Without a value of its own it is nothing.
            Some(Given::Default(None)) => x.excludes(&Const::None),
            Some(Given::Default(Some(d))) => Const::read(at.1.text(d)).is_some_and(|c| x.excludes(&c)),
        }
    }
    /// Is the fact not true of any value that can be at this place?
    fn is_ruled_out(&self, x: &Fact, file: u32, f: &File, place: u32, way: Through) -> bool {
        let read = |p: u32| { let s = f.flow.place(p).span; if s.start == NONE { None } else { Const::read(f.text(s)) } };
        if let Some(c) = read(place) { return x.excludes(&c); }
        let k = f.flow.owner(place);
        let Some(from) = f.flow.sources(f.back(), place, &|p| read(p).is_some()) else { return false };
        from.into_iter().all(|p| match read(p) {
            Some(c) => x.excludes(&c),
            None => self.parameter(f, k, p).is_some_and(|i| i != NONE && self.excluded(x, (file, f, k), i, way)),
        })
    }

    /// The name that a value says, if this is one: `ANY` if it is not known.
    /// `want` is what a caller has to have given for this path.
    pub fn said(&self, n: u32, file: u32, f: &File, way: Through, want: u32) -> u32 {
        let Some(place) = Held::said_by(n) else { return n };
        let far = self.s.cx.limit(&FAR);
        if let Some(t) = self.literal(file, f, place, way, far) { return self.name_in(&t, f); }
        self.wants(want).filter(|w| self.comes_in(file, f, place, way, far) == Some((w.file, w.function, w.at))).map_or(ANY, |w| self.name_in(&w.name, f))
    }
    /// The text or number that is surely at a place.
    fn literal(&self, file: u32, f: &File, place: u32, way: Through, far: usize) -> Option<Rc<str>> {
        let key = self.seen(file, place, way);
        if let Some(v) = self.book.borrow().told.names.get(&key) { return v.clone(); }
        let v = self.find_literal(file, f, place, way, far);
        self.book.borrow_mut().told.names.insert(key, v.clone());
        v
    }
    fn find_literal(&self, file: u32, f: &File, place: u32, way: Through, far: usize) -> Option<Rc<str>> {
        let code = |p: u32| { let s = f.flow.place(p).span; if s.start == NONE { "" } else { f.text(s) } };
        if let Some(t) = plain(code(place)) { return Some(t.into()); }
        // `${a}.${b}`, `a + "." + b`
        if let Some(parts) = template(code(place)).or_else(|| sum(code(place))) {
            let start = f.flow.place(place).span.start;
            let mut out = String::new();
            for (at, t, value) in parts {
                if !value { out += t; continue; }
                let p = f.flow.places_at(Span { start: start + at as u32, end: start + (at + t.len()) as u32 });
                out += &*self.literal(file, f, *p.first()?, way, far.checked_sub(1)?)?;
            }
            return Some(out.into());
        }
        if let Some(p) = f.same.get(&place) { return self.literal(file, f, *p, way, far.checked_sub(1)?); }
        let written = |p: u32| p != place && (f.same.contains_key(&p) || plain(code(p)).is_some() || template(code(p)).is_some() || sum(code(p)).is_some());
        let mut one: Option<Rc<str>> = None;
        for p in f.flow.sources(f.back(), place, &|p| written(p) || self.parameter(f, f.flow.owner(p), p).is_some())? {
            let t = if written(p) { self.literal(file, f, p, way, far.checked_sub(1)?)? } else {
                let k = f.flow.owner(p);
                match self.argument((file, f, k), self.parameter(f, k, p).filter(|i| *i != NONE)?, if k == f.flow.owner(place) { way } else { self.around(k, way) })? {
                    Given::Place(file, f, p, before) => self.literal(file, &f, p, before, far.checked_sub(1)?)?,
                    Given::Default(d) => plain(f.text(d?))?.into(),
                }
            };
            if one.as_ref().is_some_and(|o| *o != t) { return None; }
            one = Some(t);
        }
        one
    }

    /// A function that another one gives back uses what that was given: the way
    /// into the outer one, `k` of the same file, if the inner one was made by a
    /// call of it: `make("a")(x)`.
    fn around(&self, k: u32, way: Through) -> Through {
        (|| {
            let (file, c) = self.site(way.now()?.0);
            let f = self.file(file)?;
            let [callee] = f.flow.places_at(f.flow.calls[c as usize].callee)[..] else { return None };
            let [p] = f.flow.sources(f.back(), callee, &|p| f.call_of.contains_key(&p))?[..] else { return None };
            let c = *f.call_of.get(&p)?;
            let ([(target, true)], true) = (&f.targets[c as usize].0[..], f.targets[c as usize].1) else { return None };
            (self.function(*target)?.2 == k).then(|| Through::default().into(self.call(file, c), self.calls))
        })().unwrap_or_default()
    }
    /// What the text at a place hangs on, in the function that the last known
    /// call is made in: a parameter, or a text put together there.
    fn comes_in(&self, file: u32, f: &File, place: u32, way: Through, far: usize) -> Option<(u32, u32, u32)> {
        let made = |p: u32| { let s = f.flow.place(p).span; s.start != NONE && (template(f.text(s)).is_some() || sum(f.text(s)).is_some()) };
        let [p] = f.flow.sources(f.back(), place, &|p| p != place && f.same.contains_key(&p) || made(p) || self.parameter(f, f.flow.owner(p), p).is_some())?[..] else { return None };
        if let Some(q) = f.same.get(&p) { return self.comes_in(file, f, *q, way, far.checked_sub(1)?); }
        let k = f.flow.owner(p);
        if k == 0 || k != f.flow.owner(place) { return None; }
        let i = self.parameter(f, k, p).filter(|i| *i != NONE);
        // Whoever calls now is not known, then or at all.
        if way.now().is_none() { return (i.is_some() || made(p)).then_some((file, k, p)); }
        match self.argument((file, f, k), i?, way)? { Given::Place(file, f, p, before) => self.comes_in(file, &f, p, before, far.checked_sub(1)?), Given::Default(_) => None }
    }
    /// What a caller has to give so that the value at a place is this name.
    pub fn want(&self, file: u32, f: &File, place: u32, way: Through, name: u32) -> u32 {
        let Some((of, function, at)) = self.comes_in(file, f, place, way, self.s.cx.limit(&FAR)) else { return NONE };
        self.wanted(Want { file: of, function, at, name: self.text(name, f).into() })
    }
    fn wanted(&self, w: Want) -> u32 {
        let told = &mut self.book.borrow_mut().told;
        let next = told.wants.len() as u32;
        *told.wanted.entry(w).or_insert_with_key(|w| { told.wants.push(w.clone()); next })
    }
    /// Can this call have given what is wanted? Then what is left to want, of
    /// whoever called the caller.
    pub fn meets(&self, want: u32, (file, f, k): (u32, &File, u32), call: (u32, u32)) -> Option<u32> {
        let Some(w) = self.wants(want) else { return Some(NONE) };
        // It is for one further out to give.
        if (w.file, w.function) != (file, k) { return Some(want); }
        let (way, far) = (Through::default().into(self.call(call.0, call.1), self.calls), self.s.cx.limit(&FAR));
        match self.is_met(&w, way) {
            Some(met) => met.then_some(NONE),
            None => Some(self.comes_in(file, f, w.at, way, far).map_or(NONE, |(file, function, at)| self.wanted(Want { file, function, at, name: w.name }))),
        }
    }
    pub fn wants(&self, want: u32) -> Option<Want> { self.book.borrow().told.wants.get(want as usize).cloned() }
    /// Can it be, by the calls that led here? Nothing if they do not say.
    pub fn is_met(&self, w: &Want, way: Through) -> Option<bool> {
        let f = self.file(w.file)?;
        Some(*self.literal(w.file, &f, w.at, way, self.s.cx.limit(&FAR))? == *w.name)
    }

    /// Does the call before a joint surely put something else where this is
    /// held, or take it out?
    pub fn replaced(&self, (file, f): (u32, &File), joint: u32, held: Held, way: Through) -> bool {
        let Some((c, t, gone)) = f.over.get(&joint) else { return false };
        let t = &f.flow.touches[*t as usize];
        let Some(inside) = held.names().strip_prefix(&t.path[..]) else { return false };
        // What was put in through another name later was not there yet.
        if t.path.contains(&ANY) || f.flow.early(joint, held) { return false; }
        // Those of a list move up when one goes, so a number says little.
        let same = |g: u32, n: u32| n != ANY && self.said(g, file, f, way, NONE) == n && !self.text(n, f).bytes().all(|b| b.is_ascii_digit());
        if gone.iter().any(|g| inside.len() >= g.len() && g.iter().zip(inside).all(|(g, n)| same(*g, *n))) { return true; }
        let (targets, all) = &f.targets[*c as usize];
        let [(target, true)] = targets[..] else { return false };
        // An object itself is not replaced by what is done to it.
        if !all || inside.is_empty() || inside[0] == ANY || !self.runs(file, *c).is_empty() { return false; }
        let sure = self.book.borrow().told.stays.get(&(file, joint, held)).copied();
        if sure == Some(true) { return false; }
        let (s, now) = (self.seen(file, joint, way), way.into(self.call(file, *c), self.calls));
        if let Some(v) = self.book.borrow().told.replaced.get(&(s, held)) { return *v; }
        // Until it is known: a function that calls itself says nothing.
        self.book.borrow_mut().told.replaced.insert((s, held), false);
        let v = (|| {
            let (of, to, k) = self.function(target)?;
            let inside = self.moved(held.with(inside, held.open()), f, &to);
            let mut came: Vec<u32> = f.arguments_of(*c).filter(|a| a.place == t.given).flat_map(|a| self.given(&to, k, &a.position, self.whole)).map(|g| g.0).collect();
            came.dedup();
            let function = &to.flow.functions[k as usize];
            let [came] = came[..] else { return None };
            if function.wrapped || function.copies.contains(&came) || !function.left.iter().any(|l| l.0 == came) { return None; }
            // Mostly it does not matter who calls.
            let sure = sure.unwrap_or_else(|| {
                let v = self.stays((of, &to, k), came, inside, None);
                self.book.borrow_mut().told.stays.insert((file, joint, held), v);
                v
            });
            Some(!sure && !self.stays((of, &to, k), came, inside, Some(now)))
        })().unwrap_or(false);
        self.book.borrow_mut().told.replaced.insert((s, held), v);
        v
    }
    /// Can what is held in what comes in at a place still be there when the
    /// function comes back? Without a `way` it is only said to be if it surely
    /// can, no matter what the function is given.
    fn stays(&self, (file, f, k): (u32, &File, u32), came: u32, held: Held, way: Option<Through>) -> bool {
        let most = self.s.cx.limit(&EFFECTS);
        let mut first = self.start(file, came);
        // No fact holds then, so that it gets nowhere that needs one.
        (first.held, first.through, first.not) = (held, way.unwrap_or_default(), way.map_or(u64::MAX, |way| f.flow.fits(came, 0).unwrap_or(0) | self.ruled_out(way, file, f, k)));
        let (mut todo, mut seen) = (vec![first], FxHashSet::from_iter([first]));
        while let Some(x) = todo.pop() {
            for o in self.inside(x, f) {
                if way.is_none() && (o.ask.is_some() || f.may_go(o.place, &o.held)) { continue; }
                if f.left.get(&o.place).into_iter().flatten().any(|l| *l == (k, came)) && within(&o.held, held.names()).is_some() { return true; }
                if o.held.names() != held.names() || o.held.open() != held.open() || o.apart { if o.apart { return true; } continue; }
                if let Some(way) = way && f.may_go(o.place, &o.held) && self.replaced((file, f), o.place, o.held, way) { continue; }
                let y = State { place: o.place, held: o.held, not: o.not, ..x };
                if seen.insert(y) { todo.push(y); }
                if seen.len() > most { return way.is_some(); }
            }
        }
        false
    }

    /// The class that is called here to make an object.
    fn made(&self, file: u32, f: &File, c: u32) -> Option<u32> {
        class_called(self.s, file, f.flow.calls[c as usize].callee.end).map(|t| t as u32)
    }
    /// The class that the object at a place was surely made of.
    fn class_at(&self, file: u32, f: &File, place: u32, way: Through, far: usize) -> Option<u32> {
        let key = self.seen(file, place, way);
        if let Some(v) = self.book.borrow().told.classes.get(&key) { return *v; }
        let v = (|| {
            let mut one = None;
            for p in f.flow.sources(f.back(), place, &|p| f.call_of.contains_key(&p))? {
                let class = if let Some(c) = f.call_of.get(&p) { self.made(file, f, *c)? } else {
                    let k = f.flow.owner(p);
                    match self.argument((file, f, k), self.parameter(f, k, p)?, if k == f.flow.owner(place) { way } else { Through::default() })? { Given::Place(file, f, p, before) => self.class_at(file, &f, p, before, far.checked_sub(1)?)?, Given::Default(_) => return None }
                };
                if one.is_some_and(|o| o != class) { return None; }
                one = Some(class);
            }
            one
        })();
        self.book.borrow_mut().told.classes.insert(key, v);
        v
    }
    /// Which of several methods a call runs, by the class of its object.
    pub fn runs_for(&self, (file, f): (u32, &File), c: u32, way: Through) -> Option<u32> {
        let (targets, g) = (&f.targets[c as usize].0, &self.s.graph);
        if targets.len() < 2 { return None; }
        let object = f.arguments_of(c).find(|a| a.position == Position::Receiver)?.place;
        let mut at = self.class_at(file, f, object, way, self.s.cx.limit(&FAR))? as usize;
        let of = |t: u32| g.inc(t as usize).filter(|(e, _)| e.kind == EdgeKind::Contains).find_map(|(e, _)| g.idx(e.src()));
        let homes: Vec<(u32, Option<usize>)> = targets.iter().map(|t| (t.0, of(t.0))).collect();
        for _ in 0..self.s.cx.limit(&crate::files::BASES) {
            if let Some((t, _)) = homes.iter().find(|h| h.1 == Some(at)) { return Some(*t); }
            // With several bases it takes more to tell.
            let mut up = g.out(at).filter(|(e, _)| matches!(e.kind, EdgeKind::Extends | EdgeKind::Implements));
            let (Some((e, _)), None) = (up.next(), up.next()) else { return None };
            at = g.idx(e.dst())?;
        }
        None
    }

    /// What an object that is written out and not touched since has under a
    /// name; the inner `None` if nothing.
    fn object(&self, (file, f): (u32, &File), place: u32, name: &str, way: Through, far: usize) -> Option<Vec<Option<(u32, u32, Through)>>> {
        let mut out = vec![];
        for p in f.flow.untouched(f.back(), place)? {
            let k = f.flow.owner(p);
            if let Some(i) = self.parameter(f, k, p) {
                let Given::Place(file, f, p, before) = self.argument((file, f, k), i, if k == f.flow.owner(place) { way } else { Through::default() })? else { return None };
                out.extend(self.object((file, &f), p, name, before, far.checked_sub(1)?)?);
                continue;
            }
            let have = f.flow.part(f.back(), p, f.named(name).unwrap_or(NONE), p != place || !f.flow.is_new(f.back(), p))?;
            if have.is_empty() { out.push(None); }
            out.extend(have.into_iter().map(|p| Some((file, p, way))));
        }
        Some(out)
    }
    /// Where the part of this name of an object comes from, if the object is
    /// written out, here or in what a known function gives back.
    pub fn part(&self, file: u32, place: u32, name: &str, far: usize) -> Option<Vec<(u32, u32)>> {
        let f = self.file(file)?;
        let mut out = vec![];
        for p in f.flow.sources(f.back(), place, &|p| f.call_of.contains_key(&p))? {
            let Some(c) = f.call_of.get(&p) else { out.extend(f.flow.part(f.back(), p, f.named(name)?, false)?.into_iter().map(|p| (file, p))); continue };
            let ([(target, true)], true) = (&f.targets[*c as usize].0[..], f.targets[*c as usize].1) else { return None };
            let (at, to, k) = self.function(*target)?;
            let of = &to.flow.functions[k as usize];
            if of.wrapped || of.results.is_empty() { return None; }
            for (r, _) in &of.results { out.extend(self.part(at, *r, name, far.checked_sub(1)?)?); }
        }
        Some(out)
    }
    /// Is everything known that happens to the object made here? Else some code
    /// that nobody knows, or another file, may call its methods.
    pub fn in_sight(&self, file: u32, place: u32) -> bool {
        let most = self.s.cx.limit(&USES);
        if let Some(v) = self.book.borrow().told.sight.get(&(file, place)) { return *v; }
        self.book.borrow_mut().told.sight.insert((file, place), false);
        let Some(f) = self.file(file) else { return false };
        // `super().__init__(x)` runs a constructor too, but makes nothing.
        if f.call_of.get(&place).is_none_or(|c| self.made(file, &f, *c).is_none()) { return false; }
        // The object goes where a part would that no code names.
        let mut first = self.start(file, place);
        first.held = first.held.with(&[self.name_in("\0", &f)], false);
        let (mut todo, mut seen, mut all) = (vec![first], FxHashSet::from_iter([first]), true);
        while let Some(x) = todo.pop().filter(|_| all) {
            let Some(f) = self.file(x.file) else { all = false; break };
            all &= seen.len() <= most && !f.shares.contains_key(&x.place);
            // Given back, or left in what came in, to whoever calls.
            let out = self.inside(x, &f).filter(|o| !o.held.names().is_empty()).flat_map(|o| f.left.get(&o.place).into_iter().flatten().filter(|l| l.1 != x.place).map(|l| l.0)).collect::<Vec<_>>();
            all &= f.results.get(&x.place).into_iter().flatten().map(|r| r.0).chain(out).all(|k| !self.calls_of(x.file, &f, k).is_empty());
            for a in f.arguments.get(&x.place).into_iter().flatten() {
                let known = f.site(f.flow.arguments[*a as usize].call).is_some_and(|c| f.targets[c as usize].0.iter().any(|t| t.1) || f.modelled.contains(&c) || !self.runs(x.file, c).is_empty());
                all &= known;
            }
            self.onward(x, &mut |_, y, _| { if y.held.names().is_empty() { return; } all &= y.weak == 0; if seen.insert(y) { todo.push(y); } });
        }
        self.book.borrow_mut().told.sight.insert((file, place), all);
        all
    }

    /// For an object that was just made and handed from call to call, as in
    /// `new Query().from(a).where(b)`: the inner `None` if nothing names it,
    /// or the first of these calls, which was made on a variable. Nothing if
    /// it may come from elsewhere.
    pub fn chain_from(&self, file: u32, f: &File, mut place: u32) -> Option<Option<u32>> {
        for _ in 0..self.s.cx.limit(&CHAIN) {
            let c = *f.call_of.get(&place)?;
            if self.made(file, f, c).is_some() { return Some(None); }
            let ([(target, true)], true) = (&f.targets[c as usize].0[..], f.targets[c as usize].1) else { return None };
            // Does it give back what it is called on, and nothing else?
            let (_, to, k) = self.function(*target)?;
            let of = &to.flow.functions[k as usize];
            let own = |p: u32| of.this == p || of.parameters.iter().any(|q| q.place == p && q.position == Position::Receiver);
            if of.wrapped || of.results.is_empty() || !of.results.iter().all(|(r, _)| to.flow.sources(to.back(), *r, &own).is_some_and(|v| v.into_iter().all(own))) { return None; }
            let object = f.arguments_of(c).find(|a| a.position == Position::Receiver)?.place;
            if f.touches.get(&place).into_iter().flatten().map(|t| &f.flow.touches[*t as usize]).any(|t| t.exact && t.receiver && t.given == object) { return Some(Some(place)); }
            place = object;
        }
        None
    }
}
/// The text of code that is a text without escapes, or a number.
fn plain(code: &str) -> Option<&str> {
    let q = code.chars().next()?;
    if q.is_ascii_digit() { return code.bytes().all(|b| b.is_ascii_digit()).then_some(code); }
    if !matches!(q, '"' | '\'' | '`') { return None; }
    let inner = code.strip_prefix(q)?.strip_suffix(q)?;
    (!inner.contains([q, '\\']) && !(q == '`' && inner.contains("${"))).then_some(inner)
}
/// The same for `a + "." + b`, of names and texts, one text at least.
fn sum(code: &str) -> Option<Vec<(usize, &str, bool)>> {
    let (mut at, mut out, mut text) = (0, vec![], false);
    loop {
        at += code[at..].len() - code[at..].trim_start().len();
        let c = code[at..].chars().next()?;
        let len = if matches!(c, '"' | '\'') { code[at + 1..].find(c)? + 2 } else { code[at..].find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(code.len() - at) };
        let part = &code[at..at + len];
        match plain(part) { Some(t) if matches!(c, '"' | '\'') => { text = true; out.push((at + 1, t, false)); } _ if len > 0 && !c.is_ascii_digit() && !matches!(c, '"' | '\'') => out.push((at, part, true)), _ => return None }
        at += len;
        let rest = code[at..].trim_start();
        if rest.is_empty() { break; }
        at = code.len() - rest.strip_prefix('+')?.len();
    }
    (text && out.len() > 1).then_some(out)
}
/// The pieces of `${a}.${b}` or `f"{a}.{b}"`, each with where it starts and if
/// it is a value. Only plain names count as such.
fn template(code: &str) -> Option<Vec<(usize, &str, bool)>> {
    let (open, q, from) = if code.starts_with('`') { ("${", '`', 1) } else if code.starts_with("f\"") { ("{", '"', 2) } else if code.starts_with("f'") { ("{", '\'', 2) } else { return None };
    let end = code.len().checked_sub(1).filter(|e| *e >= from && code.ends_with(q))?;
    if code[from..end].contains([q, '\\']) || code[from..end].contains("{{") { return None; }
    let (mut at, mut out) = (from, vec![]);
    while let Some(i) = code[at..end].find(open) {
        let start = at + i + open.len();
        let close = start + code[start..end].find('}')?;
        if !code[start..close].chars().all(|c| c.is_alphanumeric() || c == '_') || close == start { return None; }
        out.push((at, &code[at..at + i], false));
        out.push((start, &code[start..close], true));
        at = close + 1;
    }
    if out.is_empty() { return None; }
    out.push((at, &code[at..end], false));
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn texts_that_are_written_out() {
        for (code, t) in [("'a'", Some("a")), ("\"a.b\"", Some("a.b")), ("12", Some("12")), ("'a' + 'b'", None), ("`${a}`", None), ("a", None), ("'\\n'", None), ("1.5", None), ("'", None), ("", None)] { assert_eq!(plain(code), t, "{code}"); }
        assert_eq!(template("`${a}.${bc}`"), Some(vec![(1, "", false), (3, "a", true), (5, ".", false), (8, "bc", true), (11, "", false)]));
        assert_eq!(sum("a + \".\" + b"), Some(vec![(0, "a", true), (5, ".", false), (10, "b", true)]));
        for t in ["a + b", "'a'", "'a' +", "a.b + 'c'", "'a' - b", "'a' + 1", ""] { assert_eq!(sum(t), None, "{t}"); }
        assert_eq!(template("f\"x{a}\"").map(|v| v.len()), Some(3));
        for t in ["`a`", "`${a.b}`", "f\"{a:>3}\"", "f\"{{a}}{b}\"", "\"{a}\"", "`${a`", "f\"", "`"] { assert_eq!(template(t), None, "{t}"); }
    }
}
