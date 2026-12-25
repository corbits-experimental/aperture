//! What can run after what, and where values can go, inside each function of
//! a file.
//!
//! [`analyze`] reads a syntax tree with the grammar words of its language
//! ([`aperture_module_api::flow`]) and returns a [`FileFlow`]: one graph of
//! execution order per function, and one graph of values for the file.
//! Every link says whether it is certain. Certain means that the text allows
//! it whatever unseen code does, except that conditions are taken to be able
//! to go both ways and calls to come back. What cannot be followed gives
//! links that are only possible, and a [`Gap`] where even that is a guess.

mod build;
mod facts;
mod fate;
mod given;
mod order;
mod solve;
mod values;
mod words;

use aperture_model::{Limit, Limits, Span};
use aperture_module_api::{LanguageModule, Vocabulary, tree_sitter::Tree};
use rustc_hash::{FxHashMap, FxHashSet};
use std::ops::Range;

pub use fate::{Fate, Fates, Guard, Sure, Taken, fates};
pub use given::{For, Given, Takes, Written, matched};
pub use facts::{Const, Fact, Holds};
pub use values::{Back, ANY, Ask, Arrival, Been, Held, How, Onward, Place, ValueRoute, ValueStep};

/// Stands for "none" where a position is expected.
pub const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NodeKind {
    Entry,
    /// The function ends and gives its result.
    Exit,
    /// It ends with an error that nothing in it takes.
    Failed,
    Step,
    /// Decides what runs next.
    Test,
    Call,
}
/// One thing that runs. The code of a `finally` has a node for each way to
/// get there, so several nodes can have the same span.
#[derive(Clone, Copy, Debug)]
pub struct Node { pub span: Span, pub kind: NodeKind, pub function: u32 }
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Next { pub from: u32, pub to: u32, pub certain: bool }

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Position {
    /// The object a method is called on; also `this`.
    Receiver,
    At(u32),
    Named(String),
    /// Somewhere among several, after or in `...rest`.
    Rest,
    /// Those of the named ones that no other parameter takes.
    NamesLeft,
    /// Each of its parts on its own, `...list`: how many come before the first
    /// one, if that can be told.
    Spread(Option<u32>),
}
/// Where a value from the caller comes in. `place` is `NONE` for `this`.
#[derive(Clone, Debug)]
pub struct Parameter { pub position: Position, pub place: u32, /// What it is if none is given.
    pub default: Option<Span> }
/// A value given to a call; who receives it is for others to find out.
#[derive(Clone, Debug)]
pub struct Argument { pub call: Span, pub callee: Span, pub position: Position, pub place: u32 }
/// A call, what it calls, and the place of what comes back.
#[derive(Clone, Copy, Debug)]
pub struct Site { pub call: Span, pub callee: Span, pub place: u32 }
/// What a call may change of what it is given: from the joint `to` the
/// changed object goes on, in which the change is under `path`, or if not
/// `exact` somewhere: then this is about all objects that may be the same.
#[derive(Clone, Debug)]
pub struct Touch { pub call: u32, pub given: u32, pub to: u32, pub path: Vec<u32>, pub exact: bool,
    /// Under which names the object is in what is given, as in `f([a])`.
    pub inside: Vec<u32>, /// It is what the call is made on.
    pub receiver: bool }
#[derive(Clone, Debug)]
pub struct Function {
    pub span: Span,
    pub name: Option<Span>,
    /// The function around it; the code of the file itself is function 0.
    pub parent: u32,
    pub nodes: Range<u32>,
    pub parameters: Vec<Parameter>,
    /// The joint that `this` or its like comes in by, if it has no place.
    pub this: u32,
    /// For what came in at a place, a joint with what the same variable holds
    /// when the function comes back: what was put into it is there as well.
    pub left: Vec<(u32, u32)>,
    /// Parameters that are a copy of what is given, so that a change to one of
    /// their fields stays in the function.
    pub copies: Vec<u32>,
    /// Places whose value it gives back, and whether that is certain.
    pub results: Vec<(u32, bool)>,
    /// The same for errors that leave it.
    pub thrown: Vec<(u32, bool)>,
    /// Its name stands for what other functions made of it.
    pub wrapped: bool,
    /// What its tests ask of names that keep their value. The bits of
    /// [`Holds`] are numbers in this list.
    pub facts: Vec<Fact>,
}
impl Function {
    pub fn entry(&self) -> u32 { self.nodes.start }
    pub fn exit(&self) -> u32 { self.nodes.start + 1 }
    pub fn failed(&self) -> u32 { self.nodes.start + 2 }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Why {
    /// Text run as code.
    Eval,
    /// A macro whose expansion is not known, or whose arguments do not parse.
    Macro,
    /// Code the parser could not read.
    Syntax,
    /// A statement that changes what names mean, or a kind of node that the
    /// language's words do not describe.
    Unfamiliar,
    /// Nested too deeply to follow.
    Deep,
}
/// A place where the links are a guess: anything around it may be missing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gap { pub why: Why, pub span: Span, pub function: u32 }

pub struct FileFlow {
    pub functions: Vec<Function>,
    pub nodes: Vec<Node>,
    /// Sorted by `from`.
    pub next: Vec<Next>,
    pub arguments: Vec<Argument>,
    pub calls: Vec<Site>,
    pub touches: Vec<Touch>,
    pub gaps: Vec<Gap>,
    /// Places whose value comes from outside this file's functions: imported
    /// or unknown names, what a `yield` gets back. Sorted.
    pub outside: Vec<u32>,
    /// Where a variable of the file itself gets a value, or something in it
    /// changes, each with the variable. Sorted.
    pub sets: Vec<(u32, u32)>,
    pub(crate) values: values::Values,
    pub(crate) bounds: Bounds,
    pub(crate) spans: Laminar,
    /// For each node: 2 if it can run without an unseen error before it, 1 if
    /// it can run, 0 if nothing leads to it.
    pub(crate) rank: Vec<u8>,
    /// By node, where something must hold.
    pub(crate) holds: FxHashMap<u32, Holds>,
    /// One bit for each node that has any: most have none.
    pub(crate) ruled: Vec<u64>,
}

const NESTING: Limit = Limit::new("flow_nesting", 1_500, "Levels of a syntax tree through which data flow and execution order are followed. Each takes 48 kB while a file is read.").within(20, 20_000);
const PARTS: Limit = Limit::new("literal_parts", 16, "Variables in one literal, such as `{a, b: [c]}`, that it is known to share objects with.");
const PART_DEPTH: Limit = Limit::new("literal_depth", 2, "Levels of one literal in which such variables are looked for.").within(0, 100);
const ORIGINS: Limit = Limit::new("object_origins", 400, "Places looked at to find where an object that changes comes from; beyond, any name of it may show the change.");
const ROUNDS: Limit = Limit::new("object_rounds", 4, "Times that changes to objects found by other changes are followed on; beyond, any name of the object may show the change.").within(0, 1_000);
const INSIDE: Limit = Limit::new("object_depth", 8, "Objects within objects through which a change counts for the outer ones too.").within(1, 1_000);
const SOURCES: Limit = Limit::new("value_sources", 100, "Places looked at to find where a value is surely from; beyond, that is unknown.");
/// On the measured programs a fourth one leaves out one path more that is none,
/// for some hundredths more work.
pub const NAMES: Limit = Limit::new("object_names", 4, "Names that are kept of where a value sits in an object, as in `a.b.c`; what is further inside may be under any name.").within(1, values::ROOM as u64);
pub const LIMITS: &[&Limit] = &[&NESTING, &PARTS, &PART_DEPTH, &ORIGINS, &ROUNDS, &INSIDE, &SOURCES, &NAMES];
/// The limits of one file, looked up once.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bounds { nesting: u32, parts: usize, part_depth: usize, origins: usize, rounds: u32, inside: u32, sources: usize, names: u8 }
impl Bounds {
    fn of(l: &Limits) -> Bounds { Bounds { nesting: l.of(&NESTING) as u32, parts: l.size(&PARTS), part_depth: l.size(&PART_DEPTH), origins: l.size(&ORIGINS), rounds: l.of(&ROUNDS) as u32, inside: l.of(&INSIDE) as u32, sources: l.size(&SOURCES), names: l.of(&NAMES) as u8 } }
}

/// Parses code that the grammar left as tokens. Returns a file with it, the
/// tree, and where the code starts in the file.
pub type Reparse<'a> = dyn Fn(&str) -> Option<(String, Tree, usize)> + 'a;

/// For whoever has the language's module, with the limits as declared.
pub fn analyze_file(module: &dyn LanguageModule, path: &str, src: &str) -> Option<FileFlow> {
    let tree = module.parse(path, src)?;
    let reparse = |code: &str| {
        let frames = module.opaque().map_or(&[][..], |o| o.1);
        frames.iter().find_map(|(a, b)| { let s = format!("{a}{code}{b}"); let t = module.parse(path, &s).filter(|t| !t.root_node().has_error())?; Some((s, t, a.len())) })
    };
    Some(analyze(src, &tree, module.vocabulary(), &reparse, &Limits::default()))
}
pub fn analyze(src: &str, tree: &Tree, vocabulary: &Vocabulary, reparse: &Reparse, limits: &Limits) -> FileFlow {
    build::file(src, tree, vocabulary, reparse, Bounds::of(limits))
}

/// One end of a question about execution order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum At { Entry(u32), Exit(u32), Failed(u32), Node(u32), Code(Span) }
/// The nodes passed, both ends included.
#[derive(Clone, Debug, PartialEq)]
pub struct Route { pub nodes: Vec<u32>, pub certain: bool }

impl FileFlow {
    /// What runs right after a node.
    pub fn after(&self, node: u32) -> &[Next] {
        let a = self.next.partition_point(|e| e.from < node);
        &self.next[a..a + self.next[a..].partition_point(|e| e.from == node)]
    }
    /// The nodes that run this code: the smallest one around it, or else all
    /// inside it.
    pub fn nodes_at(&self, code: Span) -> Vec<u32> {
        let around = self.spans.around(code);
        if around == Some(code) { return self.spans.exact(code).collect(); }
        // Making a function does not run it, so its own nodes do not count
        // where the code is a function, or has one in it.
        let home = self.functions.iter().filter(|f| f.span.contains(&code) && f.span != code).min_by_key(|f| f.span.end - f.span.start);
        let inside: Vec<u32> = self.spans.inside(code).filter(|n| home.is_none_or(|h| h.nodes.contains(n))).collect();
        if !inside.is_empty() { return inside; }
        around.map_or_else(|| self.spans.inside(code).collect(), |s| self.spans.exact(s).collect())
    }
    /// Every place inside this code, or that is it.
    pub fn places_in(&self, code: Span) -> Vec<u32> { self.values.index.iter().flat_map(|x| x.inside(code)).collect() }
    /// The innermost function around some code.
    pub fn function_at(&self, code: Span) -> u32 {
        self.functions.iter().enumerate().rev().filter(|(_, f)| f.span.contains(&code)).min_by_key(|(_, f)| f.span.end - f.span.start).map_or(0, |(i, _)| i as u32)
    }
    fn ends(&self, at: At) -> Vec<(u32, Span)> {
        let one = |n: u32| vec![(n, self.nodes[n as usize].span)];
        match at {
            At::Entry(f) => one(self.functions[f as usize].entry()),
            At::Exit(f) => one(self.functions[f as usize].exit()),
            At::Failed(f) => one(self.functions[f as usize].failed()),
            At::Node(n) => one(n),
            At::Code(s) => self.nodes_at(s).into_iter().map(|n| (n, s)).collect(),
        }
    }
    /// Can `to` run after `from` with none of `avoid` run in between or as
    /// one of them? A certain route is preferred to a possible one. Code runs
    /// "after" itself only by coming round again. `None` is certain, unless
    /// there is a [`Gap`] in the function.
    pub fn path(&self, from: At, to: At, avoid: &[Span]) -> Option<Route> {
        let (from, to) = (self.ends(from), self.ends(to));
        let mut blocked: FxHashSet<u32> = Default::default();
        // Inside the first and the last node, what counts is which part of
        // them runs first: parts run in the order in which they end.
        let mut within: Vec<(u32, Span)> = vec![];
        for a in avoid { for n in self.nodes_at(*a) { blocked.insert(n); within.push((n, *a)); } }
        let part = |n: u32, s: Span| if self.nodes[n as usize].span.contains(&s) { s } else { self.nodes[n as usize].span };
        let when = |s: Span| (s.end, std::cmp::Reverse(s.start));
        let leaves = |n: u32, s: Span| !within.iter().any(|(m, a)| *m == n && when(part(n, *a)) >= when(part(n, s)));
        let enters = |n: u32, s: Span| !within.iter().any(|(m, a)| *m == n && when(part(n, *a)) <= when(part(n, s)));
        for (n, a) in &from {
            if let Some((_, b)) = to.iter().find(|(m, b)| m == n && when(part(*n, *a)) < when(part(*n, *b)))
                && !within.iter().any(|(m, c)| m == n && (when(part(*n, *a))..=when(part(*n, *b))).contains(&when(part(*n, *c)))) { return Some(Route { nodes: vec![*n], certain: true }); }
        }
        let starts: Vec<u32> = from.iter().filter(|(n, s)| leaves(*n, *s)).map(|x| x.0).collect();
        let goals: FxHashSet<u32> = to.iter().filter(|(n, s)| enters(*n, *s)).map(|x| x.0).collect();
        if goals.is_empty() { return None; }
        let sure = self.unsure(&starts).is_none_or(|copies| copies.iter().all(|n| self.search(&[*n], &goals, &blocked, true).is_some()));
        [true, false].into_iter().filter(|c| sure || !c).find_map(|certain| self.search(&self.usual(&starts, certain), &goals, &blocked, certain).map(|nodes| Route { nodes, certain }))
    }
    /// Code can have a copy that runs only after an error, or never. What is
    /// certain after such code is what follows its other copies, if there are
    /// any.
    fn usual(&self, starts: &[u32], certain: bool) -> Vec<u32> {
        let rank = |n: &u32| self.rank[*n as usize].min(1 + certain as u8);
        let best = starts.iter().map(rank).max().unwrap_or(0);
        starts.iter().copied().filter(|n| rank(n) == best).collect()
    }
    /// Where a question about what runs after some code starts, and which of
    /// these places can lead to certain answers.
    pub fn begin(&self, code: Span) -> Vec<(u32, bool)> {
        let all = self.nodes_at(code);
        let sure = if self.unsure(&all).is_some() { vec![] } else { self.usual(&all, true) };
        self.usual(&all, false).into_iter().map(|n| (n, sure.contains(&n))).collect()
    }
    /// The copies of one piece of code, if it is not known whether any of them
    /// runs without an error: then only what follows all of them is certain.
    fn unsure(&self, starts: &[u32]) -> Option<Vec<u32>> {
        let copies = self.usual(starts, true);
        let span = |n: u32| self.nodes[n as usize].span;
        (copies.len() > 1 && copies.iter().all(|n| self.rank[*n as usize] == 1 && span(*n) == span(copies[0]))).then_some(copies)
    }
    /// Shortest first.
    fn search(&self, starts: &[u32], goals: &FxHashSet<u32>, blocked: &FxHashSet<u32>, certain: bool) -> Option<Vec<u32>> {
        let mut seen: FxHashSet<u32> = Default::default();
        let mut queue: Vec<(u32, u32)> = starts.iter().map(|n| (*n, NONE)).collect();
        let mut i = 0;
        while i < queue.len() {
            for e in self.after(queue[i].0) {
                if certain && !e.certain { continue; }
                if goals.contains(&e.to) {
                    let (mut out, mut at) = (vec![e.to], i as u32);
                    while at != NONE { let (n, up) = queue[at as usize]; out.push(n); at = up; }
                    out.reverse();
                    return Some(out);
                }
                if !blocked.contains(&e.to) && seen.insert(e.to) { queue.push((e.to, i as u32)); }
            }
            i += 1;
        }
        None
    }
    /// Everything that can run after `from`, and whether that is certain.
    pub fn runs_after(&self, from: At, avoid: &[Span]) -> Vec<(u32, bool)> {
        let blocked: FxHashSet<u32> = avoid.iter().flat_map(|a| self.nodes_at(*a)).collect();
        let starts: Vec<u32> = self.ends(from).into_iter().map(|x| x.0).filter(|n| !blocked.contains(n)).collect();
        let reach = |mut todo: Vec<u32>, certain: bool| {
            let mut seen: FxHashSet<u32> = Default::default();
            while let Some(n) = todo.pop() { for e in self.after(n) { if (e.certain || !certain) && !blocked.contains(&e.to) && seen.insert(e.to) { todo.push(e.to); } } }
            seen
        };
        let sure = match self.unsure(&starts) {
            Some(copies) => copies.into_iter().map(|n| reach(vec![n], true)).reduce(|a, b| &a & &b).unwrap_or_default(),
            None => reach(self.usual(&starts, true), true),
        };
        let mut out: Vec<(u32, bool)> = reach(self.usual(&starts, false), false).into_iter().map(|n| (n, sure.contains(&n))).collect();
        out.sort_unstable();
        out
    }
}

/// Spans that contain each other or do not touch, as those of a tree do.
pub(crate) struct Laminar { sorted: Vec<(Span, u32)>, up: Vec<u32> }
impl Laminar {
    pub(crate) fn new(mut sorted: Vec<(Span, u32)>) -> Laminar {
        sorted.sort_unstable_by_key(|(s, i)| (s.start, std::cmp::Reverse(s.end), *i));
        let (mut up, mut open): (Vec<u32>, Vec<u32>) = (vec![], vec![]);
        for (i, (s, _)) in sorted.iter().enumerate() {
            while open.last().is_some_and(|o| !sorted[*o as usize].0.contains(s)) { open.pop(); }
            up.push(open.last().copied().unwrap_or(NONE));
            open.push(i as u32);
        }
        sorted.shrink_to_fit();
        up.shrink_to_fit();
        Laminar { sorted, up }
    }
    /// Everything with exactly this span.
    pub(crate) fn exact(&self, s: Span) -> impl Iterator<Item = u32> + '_ {
        let a = self.sorted.partition_point(|(x, _)| (x.start, std::cmp::Reverse(x.end)) < (s.start, std::cmp::Reverse(s.end)));
        self.sorted[a..].iter().take_while(move |(x, _)| *x == s).map(|x| x.1)
    }
    pub(crate) fn inside(&self, s: Span) -> impl Iterator<Item = u32> + '_ {
        let a = self.sorted.partition_point(|(x, _)| x.start < s.start);
        self.sorted[a..].iter().take_while(move |(x, _)| x.start < s.end).filter(move |(x, _)| x.end <= s.end).map(|x| x.1)
    }
    /// The smallest around it.
    fn around(&self, s: Span) -> Option<Span> {
        let mut i = self.sorted.partition_point(|(x, _)| (x.start, std::cmp::Reverse(x.end)) <= (s.start, std::cmp::Reverse(s.end))).checked_sub(1)?;
        while !self.sorted[i].0.contains(&s) { if self.up[i] == NONE { return None; } i = self.up[i] as usize; }
        Some(self.sorted[i].0)
    }
}
