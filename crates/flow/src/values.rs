//! The graph of values: places in the code, joints that stand for no place,
//! and links along which a value goes.
//!
//! A value may sit inside an object. The search therefore remembers under
//! which names, so that what was stored in `o.a` comes out of `o.a` and not
//! out of `o.b`.

use crate::{FileFlow, NONE};
use aperture_model::Span;
use rustc_hash::{FxHashMap, FxHashSet};

/// How a value gets from one place to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum How {
    /// Unchanged: assigned, or read from a variable.
    Same,
    /// As before, but code in between may have changed what is in it.
    Kept,
    /// Through an operator or a template: the new value depends on it.
    Operator,
    /// Only a question about it: what a comparison says depends on it, but
    /// has nothing of it.
    Asked,
    /// Taken out of an object.
    Read,
    /// Put into an object.
    Write,
    /// Stays in an object of which another part is replaced.
    Keep,
    /// Each element in turn.
    Each,
    /// All elements into another list or object.
    Spread,
    /// Into a call: its result, or another of its arguments, may have it.
    Call,
    /// Into or out of an inner function that uses the variable.
    Outer,
    /// Given back by an inner function, to whoever calls it.
    Return,
    /// Changed through another name of the same object.
    Alias,
    /// The same, by a call, so it is not known what changed.
    AliasCall,
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct Link { pub from: u32, pub to: u32, /// Position in `paths`.
    pub path: u32, pub how: How, pub certain: bool }
/// A place in the code whose value can be followed.
#[derive(Clone, Copy, Debug)]
pub struct Place { pub span: Span, /// The node that computes it.
    pub node: u32 }

/// The name of an element whose position is not known.
pub const ANY: u32 = 0;
/// Names that this file does not have, and among them the numbers.
const FOREIGN: u32 = 1 << 31;
const NUMBER: u32 = 1 << 30;
/// A name that the value at a place says, as in `m[k]`; the rest is the place.
pub(crate) const KEY: u32 = 1 << 29;
/// Not known here.
pub(crate) fn loose(n: u32) -> bool { n == ANY || n & (FOREIGN | KEY) == KEY }
/// Names that there is room for; how many are used is a limit, `NAMES`.
pub(crate) const ROOM: usize = 4;

/// Where in the value at hand the followed value sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
struct Within { names: [u32; ROOM], len: u8, /// So many at most.
    most: u8, /// Or somewhere below that.
    open: bool, /// It was put in at this time, so earlier uses do not have it.
    since: u32 }
/// In whole words: most of the time of a search goes into these.
impl std::hash::Hash for Within {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        for two in self.names.as_chunks::<2>().0 { h.write_u64((two[0] as u64) << 32 | two[1] as u64); }
        h.write_u64((self.since as u64) << 32 | (self.len as u64) << 1 | self.open as u64);
    }
}
impl Within {
    fn new(most: u8) -> Self { Within { most, ..Default::default() } }
    fn names(&self) -> &[u32] { &self.names[..self.len as usize] }
    fn itself(&self) -> bool { self.len == 0 && !self.open }
    fn push(mut self, n: u32) -> (Self, bool) {
        let fits = self.len < self.most;
        self.names.copy_within(0..self.most as usize - 1, 1);
        self.names[0] = n;
        if fits { self.len += 1; } else { self.open = true; }
        (self, fits)
    }
    fn pop(mut self) -> Self {
        self.names.copy_within(1.., 0);
        self.len -= 1;
        self.names[self.len as usize] = 0;
        self
    }
}

#[derive(Default)]
pub(crate) struct Values {
    pub places: Vec<Place>,
    /// The function of each place.
    pub owner: Vec<u32>,
    /// Sorted by `from`; `first[p]..first[p + 1]` leave from `p`.
    pub links: Vec<Link>,
    first: Vec<u32>,
    pub names: Vec<String>,
    pub paths: Vec<Vec<u32>>,
    /// For objects known by several names: the first changes through two of
    /// them, each with the variable, the function and the time. From then on
    /// other names need not find what was put in. By place a position in
    /// `changes` and one more, as most never change: 0.
    pub changed: Vec<u32>, pub changes: Vec<[(u32, u32, u32); 2]>,
    /// May be in itself: put into itself, what was in it need not be there.
    pub knot: Vec<bool>,
    /// See `Flow::counts`.
    pub counts: Vec<(u32, bool)>,
    /// The variable that a value was read from.
    pub root: Vec<u32>,
    /// Made when its node has run, not on the way to it.
    pub late: Vec<bool>,
    /// When a node runs, roughly, and whether it can run again: what can only
    /// run later has a higher number.
    pub time: Vec<(u32, bool)>,
    /// The function of each node.
    pub home: Vec<u32>,
    /// The first and last time of each function.
    pub spans: Vec<(u32, u32)>,
    /// From here on they only stand for changes made through other names.
    pub echoes: u32,
    pub index: Option<crate::Laminar>,
    /// Names that are kept of where a value sits.
    pub most: u8,
}

/// No change.
pub(crate) const NEVER: (u32, u32, u32) = (NONE, NONE, NONE);
/// Hidden joints have no span.
pub(crate) const HIDDEN: Span = Span { start: NONE, end: NONE };

#[derive(Clone, Debug, PartialEq)]
pub struct ValueStep { pub place: u32, /// How it got here; `Same` for the first.
    pub how: How }
#[derive(Clone, Debug)]
pub struct ValueRoute {
    pub steps: Vec<ValueStep>, pub certain: bool,
    /// Under which names the value sits in the last place; empty if it is it.
    pub inside: Vec<String>,
}
/// Where in the value at hand the followed one sits: the state to go on with
/// from a place, one step at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Held(Within);
impl Held {
    /// The value itself. Of what gets into it, so many names are kept.
    pub fn whole(most: usize) -> Held { Held(Within::new(most.clamp(1, ROOM) as u8)) }
    /// Under these names instead, the outermost first; if `open`, or somewhere
    /// below.
    pub fn with(&self, names: &[u32], open: bool) -> Held { names.iter().rev().fold(Held(Within { open, ..Within::new(self.0.most) }), |h, n| Held(h.0.push(*n).0)) }
    /// The same, whenever it was put in.
    pub fn anew(self) -> Held { Held(Within { since: 0, ..self.0 }) }
    pub fn names(&self) -> &[u32] { self.0.names() }
    pub fn open(&self) -> bool { self.0.open }
    /// The number of a name that a file does not have.
    pub fn theirs(n: u32) -> Option<u32> { (n & FOREIGN != 0).then_some(n & !(FOREIGN | NUMBER)) }
    /// The name that the value at a place says.
    pub fn by(place: u32) -> u32 { if place < KEY { KEY | place } else { ANY } }
    /// The place whose value says the name.
    pub fn said_by(n: u32) -> Option<u32> { (n & (FOREIGN | KEY) == KEY).then_some(n & !KEY) }
    pub fn foreign(id: u32, name: &str) -> u32 { FOREIGN | if name.bytes().all(|b| b.is_ascii_digit()) { NUMBER } else { 0 } | id }
}
/// What has to be so for a step: that the value at `place`, a key, is this
/// name, or that it is another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Ask { pub place: u32, pub name: u32, pub is: bool }
/// One step of a value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Onward { pub place: u32, pub held: Held, pub how: How, pub certain: bool, /// Facts of the function there that cannot hold for it.
    pub not: u64, /// It may be in a later run of the function.
    pub apart: bool, pub ask: Option<Ask> }
/// The joints that were gone through, and how.
#[derive(Default)]
pub struct Been(FxHashSet<(u32, Within, bool, u64, bool, Option<Ask>)>);
/// A place that a value reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Arrival { pub place: u32, pub certain: bool }

impl Values {
    pub fn add(&mut self, span: Span, node: u32, function: u32) -> u32 {
        self.places.push(Place { span, node });
        self.owner.push(function);
        self.late.push(false);
        self.places.len() as u32 - 1
    }
    /// Nothing is added any more: give back what was set aside for it.
    pub fn trim(&mut self) {
        let Values { places, owner, links, names, paths, changed, changes, knot, counts, root, late, time, home, spans, .. } = self;
        places.shrink_to_fit();
        links.shrink_to_fit();
        names.shrink_to_fit();
        paths.shrink_to_fit();
        changes.shrink_to_fit();
        knot.shrink_to_fit();
        counts.shrink_to_fit();
        late.shrink_to_fit();
        time.shrink_to_fit();
        spans.shrink_to_fit();
        for v in [owner, changed, root, home] { v.shrink_to_fit(); }
        for p in paths { p.shrink_to_fit(); }
    }
    pub fn seal(&mut self) {
        self.links.sort_unstable_by_key(|l| (l.from, l.to, l.path, l.how as u8, !l.certain));
        self.links.dedup_by_key(|l| (l.from, l.to, l.path, l.how));
        self.first = starts(self.places.len(), self.links.iter().map(|l| l.from));
        self.changed.resize(self.places.len(), 0);
        self.knot.resize(self.places.len(), false);
    }
    fn from(&self, p: u32) -> &[Link] { &self.links[self.first[p as usize] as usize..self.first[p as usize + 1] as usize] }
    fn number(&self, n: u32) -> bool { loose(n) || if n & FOREIGN != 0 { n & NUMBER != 0 } else { self.names[n as usize].bytes().all(|b| b.is_ascii_digit()) } }
    /// Follow one link with a value that sits at `w`.
    fn step(&self, l: &Link, w: Within) -> Option<(Within, bool)> {
        let path = &self.paths[l.path as usize];
        let sure = |w: Within, s: bool| Some((w, s && l.certain));
        // Where the link is not certain it does not matter.
        let firm = || l.certain && (self.changed[l.from as usize] as usize).checked_sub(1).is_none_or(|i| self.changes[i].iter().all(|c| {
            let (var, function, time) = *c;
            *c == NEVER || var != NONE && var == self.root[l.from as usize] || function == self.owner[l.to as usize] && self.places[l.to as usize].node != NONE && self.when(l.to) < time
        }));
        match l.how {
            How::Same | How::Outer | How::Return => sure(w, w.itself() || firm()),
            How::Kept => sure(w, w.itself()),
            How::Operator | How::Asked => sure(Within { since: w.since, ..Within::new(w.most) }, w.itself()),
            How::Read if self.counts.iter().any(|c| c.0 == path[0] && if w.len == 0 { c.1 } else { loose(w.names[0]) }) => None,
            How::Read if w.len == 0 => sure(w, !w.open),
            How::Read if w.names[0] == path[0] && !loose(path[0]) => sure(w.pop(), firm()),
            How::Read if loose(w.names[0]) || loose(path[0]) => sure(w.pop(), false),
            How::Read => None,
            How::Each if w.len == 0 => sure(w, !w.open),
            How::Each => sure(w.pop(), firm() && self.number(w.names[0])),
            How::Keep if w.names().starts_with(path) => None,
            How::Keep if self.asks(l, w).is_some() => sure(w, false),
            How::Keep => sure(w, firm()),
            How::Spread if w.len > 0 && self.number(w.names[0]) => sure(w.pop().push(ANY).0, false),
            How::Spread => sure(w, false),
            How::Write | How::Alias => {
                let loose = w.len > 0 && self.knot[l.from as usize];
                let (mut w, mut fits) = (w, true);
                for n in path.iter().rev() { let (x, f) = w.push(*n); w = x; fits &= f; }
                sure(w, fits && l.how == How::Write && !loose)
            }
            How::Call | How::AliasCall => {
                let mut x = Within { open: true, since: w.since, ..Within::new(w.most) };
                for n in path.iter().rev() { x = x.push(*n).0; }
                sure(x, false)
            }
        }
    }
    /// What only whoever knows the caller can tell about such a step.
    fn asks(&self, l: &Link, w: Within) -> Option<Ask> {
        if !matches!(l.how, How::Read | How::Keep) { return None; }
        let (key, before) = self.paths[l.path as usize].split_last()?;
        let (place, name) = (Held::said_by(*key)?, *w.names().get(before.len())?);
        (!loose(name) && w.names().starts_with(before)).then_some(Ask { place, name, is: l.how == How::Read })
    }
    /// Is this before what is held was put in?
    fn early(&self, p: u32, since: u32) -> bool { self.places.get(p as usize).is_some_and(|b| b.node != NONE && { let (a, b) = self.spans[self.home[b.node as usize] as usize]; (a..=b).contains(&since) }) && self.when(p) + 1 < since }
    /// Take a link, and say whether the value is really at its end: a change
    /// through another name is followed back to where the object came from,
    /// past uses that ran before the change.
    fn arrive(&self, l: &Link, w: Within) -> Option<(Within, bool, bool)> {
        let early = |since: u32| self.early(l.to, since);
        let Some((mut x, sure)) = self.step(l, w) else {
            // What replaced a part ran before the change that is followed.
            return (l.how == How::Keep && early(w.since)).then_some((w, false, false));
        };
        if matches!(l.how, How::Alias | How::AliasCall) { x.since = w.since.max(self.when(l.from) + 1); }
        // The other function may run again, and then finds it.
        if matches!(l.how, How::Outer | How::Return) { x.since = 0; }
        if x.since == 0 { return Some((x, sure, true)); }
        let early = early(x.since);
        // What was taken out before the change is not what was put in.
        if early && (matches!(l.how, How::Operator | How::Asked) || matches!(l.how, How::Read | How::Each) && w.len > 0 && x.itself()) { return None; }
        if !early && self.places[l.to as usize].node != NONE { x.since = 0; }
        Some((x, sure, !early))
    }
    /// Later means a higher number; things that can run again and again
    /// between each other have the same one.
    pub fn when(&self, p: u32) -> u32 { self.time.get(self.places[p as usize].node as usize).map_or(0, |(t, again)| t + (*again || self.late[p as usize]) as u32) }

    pub fn at(&self, code: Span) -> Vec<u32> {
        let Some(ix) = &self.index else { return vec![] };
        let v: Vec<u32> = ix.exact(code).collect();
        if v.is_empty() { ix.inside(code).collect() } else { v }
    }
    fn search(&self, from: &[u32], avoid: &[Span], certain: bool, visit: &mut dyn FnMut(u32) -> bool) -> Option<ValueRoute> {
        let out = |p: u32| { let s = self.places[p as usize].span; s != HIDDEN && avoid.iter().any(|a| a.contains(&s)) };
        let mut seen: FxHashSet<(u32, Within)> = Default::default();
        let mut queue: Vec<(u32, Within, u32, How, bool)> = vec![];
        let whole = Within::new(self.most);
        for p in from { if !out(*p) && seen.insert((*p, whole)) { queue.push((*p, whole, NONE, How::Same, true)); } }
        let mut i = 0;
        while i < queue.len() {
            let (p, w, _, _, real) = queue[i];
            if real && self.places[p as usize].span != HIDDEN && visit(p) {
                let (mut steps, mut at) = (vec![], i as u32);
                while at != NONE {
                    let (p, _, up, how, real) = queue[at as usize];
                    if real && self.places[p as usize].span != HIDDEN { steps.push(ValueStep { place: p, how }); }
                    at = up;
                }
                steps.reverse();
                return Some(ValueRoute { steps, certain, inside: w.names().iter().map(|n| if loose(*n) { "*".into() } else { self.names[*n as usize].clone() }).collect() });
            }
            for l in self.from(p) {
                let Some((x, sure, real)) = self.arrive(l, w) else { continue };
                if certain && !sure || real && out(l.to) || !seen.insert((l.to, x)) { continue; }
                queue.push((l.to, x, i as u32, l.how, real));
            }
            i += 1;
        }
        None
    }
    /// Where can the object at `p` have come from?
    /// Each origin with the names under which it is found there. The flag
    /// says that there were too many to tell.
    pub fn origins(&self, back: &Back, p: u32, most: usize) -> (Vec<(u32, Vec<u32>)>, bool) {
        let start = Within::new(self.most);
        let mut seen: FxHashSet<(u32, Within)> = [(p, start)].into_iter().collect();
        let (mut todo, mut out) = (vec![(p, start)], vec![]);
        while let Some((p, w)) = todo.pop() {
            let mut origin = true;
            for i in back.leading(p) {
                let l = &self.links[*i as usize];
                let path = &self.paths[l.path as usize];
                let x = match l.how {
                    How::Same | How::Outer | How::Kept => w,
                    // A copy: only what is inside is shared.
                    How::Spread if w.len > 0 => w,
                    How::Keep if w.names().starts_with(path) => continue,
                    How::Keep => w,
                    How::Read | How::Each => w.push(path.first().copied().unwrap_or(ANY)).0,
                    How::Write | How::Alias if w.len as usize >= path.len() && w.names().iter().zip(path).all(|(a, b)| a == b || loose(*a) || loose(*b)) => (0..path.len()).fold(w, |w, _| w.pop()),
                    _ => continue,
                };
                // Found by this search before: the object is no less from here.
                origin &= matches!(l.how, How::Alias | How::AliasCall);
                if seen.insert((l.from, x)) { todo.push((l.from, x)); }
            }
            if origin { out.push((p, w.names().to_vec())); }
            if seen.len() > most { return (out, true); }
        }
        (out, false)
    }
}
/// Steps to one place, from `start` on: those that hold the same become one,
/// the first of them, which tells how; the certain ones come first.
fn merge(v: &mut Vec<Onward>, start: usize) {
    let whole = |o: &Onward| (o.held.0.names, o.held.0.len, o.held.0.open, o.held.0.since, o.ask);
    v[start..].sort_by_key(whole);
    let mut last = start;
    for i in start + 1..v.len() {
        let o = v[i];
        let kept = &mut v[last];
        if o.held == kept.held && o.ask == kept.ask {
            if o.certain && !kept.certain { (kept.how, kept.certain) = (o.how, true); }
            kept.not &= o.not;
            kept.apart |= o.apart;
        } else { last += 1; v[last] = o; }
    }
    v.truncate(last + 1);
    v[start..].sort_by_key(|o| !o.certain);
}
fn starts(n: usize, of: impl Iterator<Item = u32>) -> Vec<u32> {
    let mut v = vec![0u32; n + 1];
    for i in of { v[i as usize + 1] += 1; }
    for i in 0..n { v[i + 1] += v[i]; }
    v
}
/// The links by where they lead.
pub struct Back { first: Vec<u32>, links: Vec<u32> }
impl Back {
    pub(crate) fn new(v: &Values) -> Back {
        let first = starts(v.places.len(), v.links.iter().map(|l| l.to));
        let mut next = first.clone();
        let mut links = vec![0; v.links.len()];
        for (i, l) in v.links.iter().enumerate() { let n = &mut next[l.to as usize]; links[*n as usize] = i as u32; *n += 1; }
        Back { first, links }
    }
    /// Does nothing in the file lead to this place?
    pub fn is_start(&self, p: u32) -> bool { self.leading(p).is_empty() }
    pub(crate) fn leading(&self, p: u32) -> &[u32] { &self.links[self.first[p as usize] as usize..self.first[p as usize + 1] as usize] }
}

impl FileFlow {
    /// How many places there are, joints too.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize { self.values.places.len() }
    pub fn place(&self, p: u32) -> Place { self.values.places[p as usize] }
    /// Every place, in no particular order.
    pub fn places(&self) -> impl Iterator<Item = (u32, Place)> + '_ { self.values.places.iter().enumerate().filter(|(_, p)| p.span != HIDDEN).map(|(i, p)| (i as u32, *p)) }
    /// How many links between values are certain, and how many there are.
    pub fn links(&self) -> (usize, usize) { (self.values.links.iter().filter(|l| l.certain).count(), self.values.links.len()) }
    /// The places of this code, or else all inside it.
    pub fn places_at(&self, code: Span) -> Vec<u32> { self.values.at(code) }
    /// Can the value at `from` reach `to` without passing through any of
    /// `avoid`, the ends included? A certain route is preferred.
    pub fn value_path(&self, from: Span, to: Span, avoid: &[Span]) -> Option<ValueRoute> {
        let (a, b) = (self.places_at(from), self.places_at(to));
        if a.is_empty() || b.is_empty() { return None; }
        let goal: FxHashSet<u32> = b.into_iter().collect();
        [true, false].into_iter().find_map(|c| self.values.search(&a, avoid, c, &mut |p| goal.contains(&p)))
    }
    /// Every place that the values at `from` reach.
    pub fn values_from(&self, from: &[Span], avoid: &[Span]) -> Vec<Arrival> {
        let a: Vec<u32> = from.iter().flat_map(|s| self.places_at(*s)).collect();
        let mut out: FxHashMap<u32, bool> = Default::default();
        for certain in [false, true] { self.values.search(&a, avoid, certain, &mut |p| { out.insert(p, certain); false }); }
        let mut out: Vec<Arrival> = out.into_iter().map(|(place, certain)| Arrival { place, certain }).collect();
        out.sort_unstable();
        out
    }
    /// Is it unknown under which name `to` takes something out of `from`?
    pub fn takes_any(&self, from: u32, to: u32) -> bool {
        let v = &self.values;
        v.from(from).iter().any(|l| l.to == to && l.how == How::Read && v.paths[l.path as usize].first().is_some_and(|n| loose(*n)))
    }
    /// To ask `sources` more than once.
    pub fn backward(&self) -> Back { Back::new(&self.values) }
    /// Where in this file the value at a place itself comes from: back to
    /// where `stop` says, or to where it comes in. Nothing if it may also be
    /// taken out of something, computed, or given back by a call.
    pub fn sources(&self, back: &Back, p: u32, stop: &dyn Fn(u32) -> bool) -> Option<Vec<u32>> {
        let v = &self.values;
        let how = |i: &u32| v.links[*i as usize].how;
        // One name of an object that was changed through another is still that.
        let again = |p: u32| p >= v.echoes || v.places[p as usize].span == HIDDEN && !back.leading(p).is_empty() && back.leading(p).iter().all(|i| matches!(how(i), How::Alias | How::AliasCall));
        let (mut seen, mut todo, mut out) = (FxHashSet::from_iter([p]), vec![p], vec![]);
        while let Some(p) = todo.pop() {
            if stop(p) { out.push(p); continue; }
            let mut first = true;
            for i in back.leading(p) {
                let from = v.links[*i as usize].from;
                match how(i) {
                    // What is put into it does not make it another.
                    How::Alias | How::AliasCall | How::Write => continue,
                    // Nor does what a call may do to it that it is given to.
                    How::Call if v.places[p as usize].span == HIDDEN => continue,
                    How::Same | How::Kept | How::Outer | How::Keep if again(from) => continue,
                    How::Same | How::Kept | How::Outer | How::Keep => {}
                    _ => return None,
                }
                first = false;
                if seen.insert(from) { todo.push(from); }
            }
            if first { out.push(p); }
            if seen.len() > self.bounds.sources { return None; }
        }
        Some(out)
    }
    /// What an object that is written out at a place has under a name, or
    /// nothing if that cannot be told. `strict`: nor if it may have changed.
    pub fn part(&self, back: &Back, p: u32, name: u32, strict: bool) -> Option<Vec<u32>> {
        let v = &self.values;
        let mut out = vec![];
        // `{}` has nothing in it; of what is not written out, that is not said.
        if strict && back.leading(p).is_empty() { return None; }
        for l in back.leading(p).iter().map(|i| &v.links[*i as usize]) {
            // Changes through other names are for others to look at.
            if l.from >= v.echoes || matches!(l.how, How::Alias | How::AliasCall) { if strict { return None; } continue; }
            let [first, rest @ ..] = &v.paths[l.path as usize][..] else { return None };
            if l.how != How::Write || !l.certain || loose(*first) { return None; }
            if *first == name { if rest.is_empty() { out.push(l.from); } else { return None; } }
        }
        Some(out)
    }
    /// What is written into an object right where it is made, each with its
    /// name, whatever is done to it later; nothing if there is more to it.
    pub fn written(&self, back: &Back, p: u32) -> Option<Vec<(u32, u32)>> {
        let v = &self.values;
        back.leading(p).iter().map(|i| &v.links[*i as usize]).filter(|l| l.from < v.echoes && !matches!(l.how, How::Alias | How::AliasCall)).map(|l| match v.paths[l.path as usize][..] { [n] if l.how == How::Write => Some((n, l.from)), _ => None }).collect()
    }
    /// Is this object written out right here? Then it is new each time, and no
    /// change to it can have come before.
    pub fn is_new(&self, back: &Back, p: u32) -> bool {
        let v = &self.values;
        let mut all = back.leading(p).iter().map(|i| &v.links[*i as usize]).filter(|l| l.from < v.echoes).peekable();
        all.peek().is_some() && all.all(|l| l.how == How::Write)
    }
    /// Where the value at a place is from, if nothing on the way there may
    /// have changed what is in it.
    pub fn untouched(&self, back: &Back, p: u32) -> Option<Vec<u32>> {
        if self.is_new(back, p) { return Some(vec![p]); }
        let v = &self.values;
        let (mut seen, mut todo, mut out) = (FxHashSet::from_iter([p]), vec![p], vec![]);
        while let Some(p) = todo.pop() {
            let links = || back.leading(p).iter().map(|i| &v.links[*i as usize]);
            if links().all(|l| l.how != How::Same) { out.push(p); continue; }
            if links().any(|l| l.how != How::Same || !l.certain) || seen.len() > self.bounds.sources { return None; }
            for l in links() { if seen.insert(l.from) { todo.push(l.from); } }
        }
        Some(out)
    }
    /// The name under which it is there, if it is the only one.
    pub fn taken_as(&self, back: &Back, p: u32) -> Option<(u32, u32)> {
        let [l] = &back.leading(p).iter().map(|i| &self.values.links[*i as usize]).filter(|l| l.from < self.values.echoes && !matches!(l.how, How::Alias | How::AliasCall)).collect::<Vec<_>>()[..] else { return None };
        match self.values.paths[l.path as usize][..] { [n] if l.how == How::Read && !loose(n) => Some((l.from, n)), _ => None }
    }
    /// The object that the value at a place is taken out of, as in `o.m`.
    pub fn taken_from(&self, back: &Back, p: u32) -> Option<u32> {
        back.leading(p).iter().map(|i| &self.values.links[*i as usize]).find(|l| l.how == How::Read && self.values.paths[l.path as usize].len() == 1).map(|l| l.from)
    }
    /// Where the variable that is read at a place is read again, or where
    /// another function reads it at any time.
    pub fn read_again(&self, p: u32) -> impl Iterator<Item = u32> + '_ {
        let v = &self.values;
        let var = v.root.get(p as usize).copied().unwrap_or(NONE);
        let long = |q: u32| { let s = v.places[q as usize].span; s.end - s.start };
        // The variable itself, not what is in it.
        (0..v.places.len() as u32).filter(move |q| var != NONE && *q != p && v.root[*q as usize] == var && v.places[*q as usize].span != HIDDEN && long(*q) == long(p) && (v.owner[*q as usize] != v.owner[p as usize] || v.when(*q) >= v.when(p)))
    }
    pub fn name(&self, n: u32) -> &str { if loose(n) { "*" } else { &self.values.names[n as usize] } }
    /// Is this before what is held was put in, by a change through another
    /// name of the object?
    pub fn early(&self, place: u32, held: Held) -> bool { held.0.since != 0 && self.values.early(place, held.0.since) }
    pub fn names(&self) -> &[String] { &self.values.names }
    /// The name that some code would be as an index, if it is written out.
    pub fn key(&self, code: &str) -> Option<u32> {
        let quoted = code.len() >= 2 && code.starts_with(['"', '\'', '`']) && code.ends_with(['"', '\'', '`']);
        if !quoted && !code.bytes().all(|b| b.is_ascii_digit()) { return None; }
        let t = code.trim_matches(['"', '\'', '`']);
        self.values.names.iter().position(|n| n == t).map(|i| i as u32)
    }
    /// The function whose code has this place.
    pub fn owner(&self, p: u32) -> u32 { self.values.owner[p as usize] }
    /// One step from a place, for whoever keeps the state: to every next place
    /// that has code, and to joints that are a `stop`. Steps by a call that
    /// `skip` knows more about are left out.
    /// `not` has the facts that do not hold where the value comes from; it goes
    /// nowhere that needs one of them. What was reached by way of a joint in
    /// `been` is not told again.
    pub fn onward(&self, place: u32, held: Held, not: u64, stop: &dyn Fn(u32, &Held) -> bool, skip: &dyn Fn(u32, u32) -> bool, been: &mut Been) -> Vec<Onward> {
        let v = &self.values;
        let mut out: Vec<Onward> = vec![];
        let seen = &mut been.0;
        let mut todo = vec![(place, held.0, true, not, false, None)];
        while let Some((p, w, sure, not, apart, ask)) = todo.pop() {
            for l in v.from(p) {
                if matches!(l.how, How::Call | How::AliasCall) && skip(p, l.to) { continue; }
                // By another function it may come back in a later run of this.
                let stays = not != 0 && v.owner[p as usize] == v.owner[l.to as usize] && !matches!(l.how, How::Outer | How::Return | How::Alias | How::AliasCall);
                let apart = apart || matches!(l.how, How::Outer | How::Alias | How::AliasCall);
                let Some(not) = self.fits(l.to, if stays { not } else { 0 }) else { continue };
                let Some((x, s, real)) = v.arrive(l, w) else { continue };
                let s = s && sure;
                let ask = ask.or_else(|| v.asks(l, w));
                if stop(l.to, &Held(x)) || real && v.places[l.to as usize].span != HIDDEN {
                    out.push(Onward { place: l.to, held: Held(x), how: l.how, certain: s, not, apart, ask });
                } else if seen.insert((l.to, x, s, not, apart, ask)) { todo.push((l.to, x, s, not, apart, ask)); }
            }
        }
        if out.len() < 2 { return out; }
        // By place, and what gets to the same one in the order it was found:
        // sorting numbers is far quicker than moving the steps about. They come in
        // runs that are sorted already, which this sort makes use of.
        let mut order: Vec<u64> = out.iter().enumerate().map(|(i, o)| (o.place as u64) << 32 | i as u64).collect();
        order.sort();
        let mut sorted: Vec<Onward> = Vec::with_capacity(out.len());
        for same in order.chunk_by(|a, b| a >> 32 == b >> 32) {
            let start = sorted.len();
            sorted.extend(same.iter().map(|i| out[*i as u32 as usize]));
            if same.len() > 1 { merge(&mut sorted, start); }
        }
        sorted
    }
    /// What cannot hold any more once a value is at a place, or nothing if it
    /// cannot get there.
    pub fn fits(&self, place: u32, not: u64) -> Option<u64> { self.runs_with(self.values.places[place as usize].node, not) }
    /// The same for a node that runs.
    pub fn runs_with(&self, node: u32, not: u64) -> Option<u64> {
        if self.ruled.get(node as usize / 64).is_none_or(|w| w >> (node % 64) & 1 == 0) { return Some(not); }
        let h = &self.holds[&node];
        (h.these & not == 0).then_some(not | h.not)
    }
    /// The places a value goes to next. Following these alone loses under
    /// which name a value sits in an object; `value_path` does not.
    pub fn flows(&self, from: u32) -> Vec<(u32, How, bool)> {
        let v = &self.values;
        let here = v.places[from as usize].span;
        let mut best: FxHashMap<u32, (How, bool)> = Default::default();
        let mut seen: FxHashSet<(u32, Within, How, bool)> = Default::default();
        let mut todo = vec![(from, Within::new(v.most), How::Same, true)];
        while let Some((p, w, how, sure)) = todo.pop() {
            for l in v.from(p) {
                // Between places only joints: any name can be behind them.
                let Some((x, s, real)) = v.arrive(l, w) else { continue };
                let how = if how == How::Same { l.how } else { how };
                let s = s && sure;
                if real && v.places[l.to as usize].span != HIDDEN && v.places[l.to as usize].span != here {
                    let b = best.entry(l.to).or_insert((how, s));
                    if s && !b.1 { *b = (how, s); }
                } else if seen.insert((l.to, x, how, s)) { todo.push((l.to, x, how, s)); }
            }
        }
        let mut out: Vec<_> = best.into_iter().map(|(p, (h, s))| (p, h, s)).collect();
        out.sort_unstable_by_key(|x| x.0);
        out
    }
}
