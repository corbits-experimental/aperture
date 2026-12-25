//! Functions that are kept in a variable, a list or a field and called from
//! there: `for (const f of this.listeners) f(x)`. A function is a value like
//! any other, so it is followed by the same steps as data, from where it is
//! written to every call that nothing else is known of.

use crate::data::{State, Walk};
use crate::given::Want;
use aperture_flow::{NONE, Position};
use aperture_model::Limit;
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::VecDeque;
use std::sync::Arc;

/// A function or a call by its file and its number there, or a place.
pub type Id = (u32, u32);
/// A function as a call finds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Run { pub function: Id, /// What gave it some of its arguments, by its number in `Stored::bound`.
    pub bound: Option<u32>, /// Where its object is, as `o` in `o.m`.
    pub object: Option<Id>, /// What a caller must have given for the call to find it, by its number in
    /// `Stored::wants`.
    pub want: Option<u32> }
/// A call that gives a function some arguments, as `partial(f, a)`, and what
/// gave it others before.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Bound { pub call: Id, pub before: Option<u32> }
#[derive(Default)]
pub struct Stored { bound: Vec<Bound>, wants: Vec<Want>, runs: FxHashMap<Id, Vec<Run>>, enters: FxHashMap<Id, Vec<(Id, Id, Position)>>, by: FxHashMap<(u32, u32), Vec<(u32, u32)>>, only: FxHashSet<(u32, u32)> }
/// Few are kept far from where they are written, and there are many.
pub(crate) const PLACES: Limit = Limit::new("stored_places", 400, "Places to which one function is followed when it is stored or handed on; calls that get it further on are not known.").within(1, 100_000_000);
pub(crate) const ROUNDS: Limit = Limit::new("stored_rounds", 3, "Times that functions are followed on through calls found by following others.").within(1, 1_000);
/// Calls that a function is handed on through, looking back.
pub(crate) const BACK: Limit = Limit::new("stored_callers", 4, "Callers looked back through to tell that a call surely runs one of the functions found.").within(0, 1_000);
/// Where following one function led.
#[derive(Default)]
struct Trail { /// Calls that it is what they call.
    called: Vec<(Id, Option<Want>)>, /// Calls that get it, and functions that give it back.
    handed: Vec<(u32, u32)>, given: Vec<(u32, u32)>, /// Calls that give it its first arguments.
    bound: Vec<(u32, u32)> }
impl Stored {
    /// What a call may run.
    pub fn runs(&self, call: Id) -> &[Run] { self.runs.get(&call).map_or(&[], |v| v) }
    pub fn want(&self, r: &Run) -> Option<&Want> { self.wants.get(r.want? as usize) }
    /// The calls that may run a function.
    pub fn by(&self, function: (u32, u32)) -> &[(u32, u32)] { self.by.get(&function).map_or(&[], |v| v) }

    /// Calls and functions that get what is at a place where the function
    /// was made ready: its object, or an argument it has already.
    pub fn enters(&self, place: Id) -> &[(Id, Id, Position)] { self.enters.get(&place).map_or(&[], |v| v) }

    /// The calls that made a function ready, the first one first.
    pub fn bound(&self, r: &Run) -> Vec<Id> {
        let mut out: Vec<Id> = std::iter::successors(r.bound, |b| self.bound[*b as usize].before).map(|b| self.bound[b as usize].call).collect();
        out.reverse();
        out
    }

    /// Can the call run nothing but these? Something from a library may come
    /// to the same call: `map(a, f)` and `map(a, strings.ToUpper)`.
    pub fn only(&self, call: (u32, u32)) -> bool { self.only.contains(&call) }

    /// What is known so far is of use for what comes next: in `a(1)(f)` the
    /// second call gets `f` only once it is known what the first gives back.
    pub(crate) fn find(w: &Walk) -> Arc<Stored> {
        // Where a call has what it calls.
        let mut open = Open::default();
        let all = w.files.every(w.s);
        for (file, f) in &all { for (c, site) in f.flow.calls.iter().enumerate() {
            // A wrapped function is called by way of what wraps it.
            let wrapped = f.targets[c].0.iter().any(|t| w.function(t.0).is_some_and(|(_, f, k)| f.flow.functions[k as usize].wrapped));
            if !f.targets[c].0.is_empty() && !wrapped || f.modelled.contains(&(c as u32)) { continue; }
            for p in f.flow.places_at(site.callee) { open.calls.entry((*file, p)).or_default().push(c as u32); }
        } }
        for (file, f) in &all { open.binds.extend(f.bound.iter().map(|(c, b)| ((*file, b.function), *c))); }
        let mut todo: Vec<(Run, Id)> = vec![];
        let run = |function| Run { function, bound: None, object: None, want: None };
        for (file, f) in &all {
            for (k, function) in f.flow.functions.iter().enumerate().skip(1) { todo.extend(f.flow.places_at(function.span).into_iter().map(|p| (run((*file, k as u32)), (*file, p)))); }
            todo.extend(w.mentions(*file, f).into_iter().map(|(place, to)| (run(to), (*file, place))));
        }
        let mut starts: FxHashMap<(u32, u32), Vec<(u32, u32)>> = FxHashMap::default();
        for (run, from) in &todo { starts.entry(*from).or_default().push(run.function); }
        let mut sources = Sources { w, starts };
        let mut out = Stored::default();
        for _ in 0..w.s.cx.limit(&ROUNDS) {
            let mut ways = Ways::default();
            let mut went: Vec<(Run, Id, Trail)> = vec![];
            while let Some((mut run, from)) = todo.pop() {
                if w.s.cx.progress.over() { break; }
                let trail = follow(w, &open, &mut ways, from);
                if (!trail.called.is_empty() || !trail.bound.is_empty()) && run.object.is_none() && run.bound.is_none() { run.object = sources.object(run.function, from); }
                for (c, want) in &trail.called {
                    let want = want.as_ref().map(|w| out.wants.iter().position(|x| x == w).unwrap_or_else(|| { out.wants.push(w.clone()); out.wants.len() - 1 }) as u32);
                    out.runs.entry(*c).or_default().push(Run { want, ..run });
                    out.by.entry(run.function).or_default().push(*c);
                }
                for c in &trail.bound {
                    let Some(f) = w.file(c.0) else { continue };
                    let next = Bound { call: *c, before: run.bound };
                    let n = out.bound.iter().position(|b| *b == next).unwrap_or_else(|| { out.bound.push(next); out.bound.len() - 1 });
                    // The first `bind` decides on the object.
                    let object = run.object.filter(|_| run.bound.is_some()).or(f.bound[&c.1].object.map(|o| (c.0, o))).or(run.object);
                    let next = (Run { bound: Some(n as u32), object, ..run }, (c.0, f.flow.calls[c.1 as usize].place));
                    let of = sources.starts.entry(next.1).or_default();
                    if of.contains(&run.function) { continue; }
                    of.push(run.function);
                    todo.push(next);
                }
                went.push((run, from, trail));
            }
            for v in out.runs.values_mut() { v.sort_unstable(); v.dedup(); }
            for v in out.by.values_mut() { v.sort_unstable(); v.dedup(); }
            // Only those that go further with what is known now.
            let old = w.known();
            todo = went.into_iter().filter(|(_, _, t)| t.handed.iter().any(|c| old.runs(*c) != out.runs(*c)) || t.given.iter().any(|k| old.by(*k) != out.by(*k))).map(|x| (x.0, x.1)).collect();
            *w.stored.borrow_mut() = Arc::new(Stored { runs: out.runs.clone(), by: out.by.clone(), bound: out.bound.clone(), wants: out.wants.clone(), ..Default::default() });
            if todo.is_empty() || w.s.cx.progress.over() { break; }
        }
        let back = w.s.cx.limit(&BACK);
        for (call, runs) in &out.runs {
            for r in runs { for (place, at) in w.ready_with(r) { out.enters.entry(place).or_default().push((*call, r.function, at)); } }
            let Some(f) = w.file(call.0) else { continue };
            let at = f.flow.places_at(f.flow.calls[call.1 as usize].callee);
            if !at.is_empty() && at.into_iter().all(|p| sources.within(runs, call.0, p, back)) { out.only.insert(*call); }
        }
        Arc::new(out)
    }
}
/// Where functions are written, and the way back to there.
struct Sources<'a, 'b> { w: &'a Walk<'b>, starts: FxHashMap<(u32, u32), Vec<(u32, u32)>> }
impl Sources<'_, '_> {
    /// The object of a method that is named at a place, if the method has a
    /// use for it.
    fn object(&mut self, (file, k): Id, from: Id) -> Option<Id> {
        let of = &self.w.file(file)?.flow.functions[k as usize];
        if of.this == NONE && !of.parameters.iter().any(|p| p.position == Position::Receiver) { return None; }
        let f = self.w.file(from.0)?;
        Some((from.0, f.flow.taken_from(f.back(), from.1)?))
    }
    /// Is each value that can be at this place one of these functions?
    fn within(&mut self, known: &[Run], file: u32, place: u32, depth: usize) -> bool {
        let Some(f) = self.w.file(file) else { return false };
        let Some(from) = f.flow.sources(f.back(), place, &|p| self.starts.contains_key(&(file, p))) else {
            // `o.m`, where `o` is written out: `{ m() { … } }`.
            let Some(parts) = f.flow.taken_as(f.back(), place).and_then(|(o, n)| self.w.part(file, o, f.flow.name(n), depth)) else { return false };
            return !parts.is_empty() && parts.into_iter().all(|(file, p)| self.within(known, file, p, depth));
        };
        from.into_iter().all(|p| {
            if let Some(v) = self.starts.get(&(file, p)) { return v.iter().all(|k| known.iter().any(|r| r.function == *k)); }
            if depth == 0 { return false; }
            // What a function is given, all its callers have to tell.
            let Some((k, at)) = f.flow.functions.iter().enumerate().find_map(|(k, x)| Some((k as u32, x.parameters.iter().find(|q| q.place == p)?.position.clone()))) else { return false };
            let calls = self.w.calls_of(file, &f, k);
            !calls.is_empty() && calls.into_iter().all(|(file, c)| {
                if self.w.runs(file, c).iter().any(|r| r.bound.is_some()) { return false; }
                let Some(f) = self.w.file(file) else { return false };
                let given: Vec<u32> = f.arguments_of(c).filter(|a| a.position == at).map(|a| a.place).collect();
                !given.is_empty() && given.into_iter().all(|p| p != NONE && self.within(known, file, p, depth - 1))
            })
        })
    }
}
/// Where each state goes on, all in one list. Many functions come by the same
/// ones, such as an object that holds them all.
#[derive(Default)]
struct Ways { of: FxHashMap<State, (u32, u32)>, all: Vec<State> }
impl Ways {
    fn after(&mut self, w: &Walk, x: State) -> std::ops::Range<usize> {
        let (start, all) = (self.all.len() as u32, &mut self.all);
        let (a, b) = *self.of.entry(x).or_insert_with(|| { w.onward(x, &mut |_, y, _| if y.is_sound() { all.push(y); }); (start, all.len() as u32) });
        a as usize..b as usize
    }
}
/// Where a call has what it calls, and where one has the function that it
/// gives arguments to.
#[derive(Default)]
struct Open { calls: FxHashMap<Id, Vec<u32>>, binds: FxHashMap<Id, u32> }
fn follow(w: &Walk, open: &Open, ways: &mut Ways, from: (u32, u32)) -> Trail {
    let most = w.s.cx.limit(&PLACES);
    let first = w.start(from.0, from.1);
    let (mut todo, mut seen, mut trail) = (VecDeque::from([first]), FxHashSet::from_iter([first]), Trail::default());
    while let Some(x) = todo.pop_front() {
        // It is called only where it is the value itself.
        if x.is_whole() {
            trail.called.extend(open.calls.get(&(x.file, x.place)).into_iter().flatten().map(|c| ((x.file, *c), w.wants(x.want))));
            trail.bound.extend(open.binds.get(&(x.file, x.place)).map(|c| (x.file, *c)));
        }
        w.given_to(x, &mut trail.handed, &mut trail.given);
        // Nothing further would be looked at.
        if seen.len() >= most { continue; }
        // What a call gives back is not what it calls.
        let here: Vec<Id> = open.calls.get(&(x.file, x.place)).into_iter().flatten().filter_map(|c| Some((x.file, w.file(x.file)?.flow.calls[*c as usize].place))).collect();
        for i in ways.after(w, x) { let y = ways.all[i]; if !here.contains(&(y.file, y.place)) && seen.len() < most && seen.insert(y) { todo.push_back(y); } }
    }
    trail
}
