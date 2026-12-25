//! Reads a syntax tree once, in the order in which it runs, and writes down
//! both graphs. What a node kind does comes from the language's table; this
//! file knows forms, not languages.

mod assign;
mod calls;
mod control;
mod expressions;
mod functions;
mod names;
mod objects;

use crate::order::{Graph, times};
use crate::solve::{Solver, Use};
use crate::facts::{Asked, Const, Holds, Variable};
use crate::values::{ANY, KEY, loose, Back, HIDDEN, How, Link, NEVER, Values};
use crate::words::Words;
use crate::*;
use aperture_module_api::flow::{Cases, Expands, Form, Fresh, Hoist, Named, Part};
use rustc_hash::FxHashMap;

type Syn<'t> = aperture_module_api::tree_sitter::Node<'t>;
const ENTRY: u32 = 0;
const EXIT: u32 = 1;
const FAILED: u32 = 2;
/// Up to here an ordinary thread's stack is enough.
const SHALLOW: u32 = 60;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Edge { pub from: u32, pub to: u32, pub certain: bool, /// Leaves before the node is done.
    pub early: bool, /// What holds on this way, by its number in `Body::asked` from 1.
    pub fact: u32 }
/// A variable gets a new value while a node runs.
pub(crate) struct Set { pub var: u32, pub place: u32 }
/// A variable is read into a place, after so many of the node's own changes.
pub(crate) struct Read { pub var: u32, pub node: u32, pub before: u32, pub to: u32, pub how: How, pub path: u32 }

/// Where something that has yet to be connected comes from.
#[derive(Clone, Copy)]
struct End { node: u32, certain: bool, early: bool, fact: u32 }
type Ends = Vec<End>;
/// Values that go along, and whether that is certain.
type Given = Vec<(u32, bool)>;

#[derive(Clone, Copy, PartialEq)]
enum Kind { Variable, /// The name of a function or class.
    Fixed, /// Declared elsewhere or nowhere.
    Outside }
struct Var { owner: u32, kind: Kind, /// Used by a function that does not own it.
    shared: bool, /// Can be written through a pointer.
    pointed: bool, /// Function, place, and whether it replaces the value.
    sets: Vec<(u32, u32, bool)> }

struct Scope<'a> { names: FxHashMap<&'a str, u32>, function: u32, /// Hides its names from functions in it.
    private: bool }

#[derive(Clone, Copy, PartialEq)]
enum Jump { Break(usize), Continue(usize), Return, Fail }
enum Frame<'a> {
    Loop { labels: Vec<&'a str>, breaks: Ends, continues: Ends, values: Given },
    /// `any`: a `break` without a label ends it.
    Leave { labels: Vec<&'a str>, any: bool, breaks: Ends, falls: Ends, values: Given },
    Handler { ends: Ends, values: Given },
    Finally { waiting: Vec<(Jump, Ends, Given)> },
}
/// A change to an object, to be followed to its other names.
struct Change { object: u32, /// `NONE`: something was taken out.
    value: u32, path: u32, open: bool, /// Made through this variable, which has seen it, or `NONE`.
    root: u32 }

/// The function being read.
struct Body<'a> {
    id: u32,
    nodes: Vec<(Span, NodeKind)>,
    edges: Vec<Edge>,
    /// What the next node runs after.
    ends: Ends,
    /// Reads and places that belong to the next node.
    waiting: Vec<(u32, u32, How, u32)>,
    fresh: Vec<u32>,
    fails: bool,
    reads: Vec<Read>,
    sets: Vec<Vec<Set>>,
    /// What tests ask, each answer on its own.
    asked: Vec<Asked>,
    frames: Vec<Frame<'a>>,
    labels: Vec<&'a str>,
    /// What this statement has read so far.
    seen: Vec<(u32, u32)>,
    gotos: Vec<(Ends, &'a str)>,
    marks: Vec<(&'a str, u32)>,
    defers: Vec<(u32, Called<'a>)>,
    parameters: Vec<Parameter>,
    results: Given,
    thrown: Given,
    /// Parameters from here on are given by name.
    named: bool,
    recovers: bool,
    /// Variables that hold the results, and where they are named.
    gives: Vec<(u32, Span)>,
    /// The place of each parameter that has a name, and its variable.
    given: Vec<(u32, u32)>, left: Vec<(u32, u32)>, copies: Vec<u32>,
}
/// An evaluated call that has yet to run.
#[derive(Clone)]
struct Called<'a> { span: Span, callee: Span, name: &'a str, function: u32, inputs: Vec<Input>, inner: Vec<u32>, arguments: Vec<Argument> }
/// An object or argument, and the variable it hangs on.
#[derive(Clone)]
struct Input { value: u32, root: Option<(u32, Vec<u32>)>, /// Objects of variables that it was built with, and where in it.
    parts: Vec<(Vec<u32>, (u32, Vec<u32>))> }
/// Nodes of calls that were put off: those still to run and whether each is
/// sure, which of them this is, and where it all ends.
type Known = FxHashMap<(Vec<(usize, bool)>, usize, u32), u32>;
/// The left side of an assignment, its parts evaluated.
struct Target { object: u32, name: u32, root: Option<(u32, Vec<u32>)>, /// How often the variable had been set.
    sets: usize }

#[derive(Clone, Copy, PartialEq)]
enum Mode { /// Declares names.
    New, /// Uses those that exist.
    Set }

pub(crate) struct Build<'a> {
    src: &'a str, w: std::rc::Rc<Words>, reparse: &'a Reparse<'a>, bounds: Bounds,
    /// What to add to a position, for code parsed apart from its file.
    shift: i64,
    depth: u32,
    v: Values,
    names: FxHashMap<&'a str, u32>, paths: FxHashMap<Vec<u32>, u32>,
    vars: Vec<Var>, declared: FxHashMap<Span, u32>, outer: FxHashMap<&'a str, u32>,
    scopes: Vec<Scope<'a>>,
    b: Body<'a>,
    functions: Vec<Function>, done: FxHashMap<Span, u32>,
    nodes: Vec<Vec<Node>>, next: Vec<Vec<Edge>>,
    asked: Vec<Vec<Asked>>,
    uses: Vec<Use>, start: FxHashMap<u32, u32>,
    /// Keys are values here.
    keyed: u32,
    ready: FxHashMap<usize, Target>,
    changes: Vec<Change>,
    arguments: Vec<Argument>, calls: Vec<Site>, touches: Vec<Touch>, gaps: Vec<Gap>, outside: Vec<u32>,
    /// Functions handed to a call, by the place that stands for them.
    literals: FxHashMap<u32, u32>,
    /// Places of called functions.
    callees: rustc_hash::FxHashSet<u32>,
    /// Values put into objects that exist already.
    stored: Vec<u32>,
    /// Numbers and texts: nothing can be put into them.
    plain: Vec<u32>,
    recovering: rustc_hash::FxHashSet<u32>,
}

fn deepest(tree: &Tree) -> u32 {
    let (mut c, mut d, mut most) = (tree.walk(), 0u32, 0);
    loop {
        if c.goto_first_child() { d += 1; most = most.max(d); continue; }
        while !c.goto_next_sibling() { if !c.goto_parent() { return most; } d -= 1; }
    }
}
pub(crate) fn file(src: &str, tree: &Tree, vocabulary: &Vocabulary, reparse: &Reparse, bounds: Bounds) -> FileFlow {
    let depth = deepest(tree);
    let run = |reparse: &Reparse| Build::new(src, Words::of(&tree.language(), vocabulary), reparse, bounds).file(tree);
    if depth <= SHALLOW { return run(reparse); }
    // Generated code can nest so deeply that reading it needs its own stack.
    // The caller's parser may not be shared, so its answers come by message.
    let (ask, asked) = std::sync::mpsc::channel::<String>();
    let (answer, answers) = std::sync::mpsc::channel();
    std::thread::scope(|s| {
        let size = 8 * 1024 * 1024 + depth.min(bounds.nesting) as usize * 48 * 1024;
        let t = std::thread::Builder::new().stack_size(size).spawn_scoped(s, move || {
            let far = |code: &str| { ask.send(code.into()).ok()?; answers.recv().ok()? };
            Build::new(src, Words::of(&tree.language(), vocabulary), &far, bounds).file(tree)
        }).expect("a thread");
        for code in asked { if answer.send(reparse(&code)).is_err() { break; } }
        match t.join() { Ok(f) => f, Err(e) => std::panic::resume_unwind(e) }
    })
}

fn body<'a>(id: u32, head: Span, end: u32) -> Body<'a> {
    let last = Span { start: end, end };
    Body {
        id, nodes: vec![(head, NodeKind::Entry), (last, NodeKind::Exit), (last, NodeKind::Failed)], edges: vec![], ends: vec![End { node: ENTRY, certain: true, early: false, fact: 0 }],
        waiting: vec![], fresh: vec![], fails: false, reads: vec![], sets: vec![vec![], vec![], vec![]], asked: vec![], frames: vec![], seen: vec![], labels: vec![], gotos: vec![], marks: vec![], defers: vec![],
        parameters: vec![], results: vec![], thrown: vec![], named: false, recovers: false, gives: vec![], given: vec![], left: vec![], copies: vec![],
    }
}

impl<'a> Build<'a> {
    fn new(src: &'a str, w: std::rc::Rc<Words>, reparse: &'a Reparse<'a>, bounds: Bounds) -> Self {
        let mut v = Values::default();
        v.most = bounds.names;
        v.names.push("*".into());
        v.paths.push(vec![]);
        Build {
            src, w, reparse, bounds, shift: 0, depth: 0, v, names: Default::default(), paths: [(vec![], 0)].into_iter().collect(), vars: vec![], declared: Default::default(), outer: Default::default(),
            scopes: vec![], b: body(0, Span { start: 0, end: 0 }, src.len() as u32), functions: vec![], done: Default::default(), nodes: vec![], next: vec![], asked: vec![], uses: vec![], start: Default::default(),
            keyed: 0, ready: Default::default(), changes: vec![], arguments: vec![], calls: vec![], touches: vec![], gaps: vec![], outside: vec![], literals: Default::default(), callees: Default::default(), stored: vec![], plain: vec![], recovering: Default::default(),
        }
    }

    // ---- The syntax tree ----
    fn span(&self, n: Syn) -> Span { Span { start: (n.start_byte() as i64 + self.shift) as u32, end: (n.end_byte() as i64 + self.shift) as u32 } }
    fn text(&self, n: Syn) -> &'a str { self.src.get(self.span(n).start as usize..self.span(n).end as usize).unwrap_or("") }
    fn form(&self, n: Syn) -> Form { self.w.form(n) }
    fn kids<'t>(&self, n: Syn<'t>) -> Vec<Syn<'t>> {
        if n.child_count() == 0 { return vec![]; }
        let mut c = n.walk();
        n.named_children(&mut c).filter(|k| !k.is_extra() || k.is_error()).collect()
    }
    /// The children that run.
    fn live<'t>(&self, n: Syn<'t>) -> Vec<Syn<'t>> { let mut k = self.kids(n); k.retain(|k| self.form(*k) != Form::Skip); k }
    fn part<'t>(&self, n: Syn<'t>, p: Part) -> Option<Syn<'t>> {
        match p {
            Part::Field(f) => n.child_by_field_name(f).and_then(|k| if k.is_named() { Some(k) } else { self.parts(n, p).into_iter().next() }),
            Part::Nth(i) => self.kids(n).into_iter().nth(i),
            Part::Kind(k) => self.kids(n).into_iter().find(|x| x.kind() == k),
            Part::Missing => None,
        }
    }
    fn parts<'t>(&self, n: Syn<'t>, p: Part) -> Vec<Syn<'t>> {
        match p {
            Part::Field(f) => { let mut c = n.walk(); n.children_by_field_name(f, &mut c).filter(|k| k.is_named()).collect() }
            _ => self.part(n, p).into_iter().collect(),
        }
    }
    fn word(&self, n: Syn, words: &[&str]) -> bool {
        let mut c = n.walk();
        n.children(&mut c).any(|k| !k.is_named() && words.contains(&k.kind()))
    }
    fn operator<'t>(&self, n: Syn<'t>) -> &'t str {
        if let Some(o) = n.child_by_field_name("operator") { return o.kind(); }
        let mut c = n.walk();
        n.children(&mut c).find(|k| !k.is_named()).map_or("", |k| k.kind())
    }
    /// Without the parentheses, casts and semicolons around it.
    fn core<'t>(&self, mut n: Syn<'t>) -> Syn<'t> {
        while self.form(n) == Form::Pass { match self.live(n).as_slice() { [k] => n = *k, _ => break } }
        n
    }
    fn label(&self, n: Syn) -> Option<&'a str> { self.kids(n).into_iter().find(|k| self.w.label(*k)).map(|k| self.text(k)) }

    // ---- Values ----
    fn place(&mut self, span: Span) -> u32 {
        let p = self.v.add(span, NONE, self.b.id);
        self.b.fresh.push(p);
        p
    }
    fn put(&mut self, n: Syn) -> u32 { let s = self.span(n); self.place(s) }
    fn joint(&mut self) -> u32 { self.place(HIDDEN) }
    fn link(&mut self, from: u32, to: u32, how: How, path: u32, certain: bool) { if from != NONE && to != NONE { self.v.links.push(Link { from, to, path, how, certain }); } }
    fn same(&mut self, from: u32, to: u32) { self.link(from, to, How::Same, 0, true); }
    fn name(&mut self, s: &'a str) -> u32 {
        let s = s.trim_matches(['"', '\'', '`']);
        if let Some(i) = self.names.get(s) { return *i; }
        self.v.names.push(s.into());
        self.names.insert(s, self.v.names.len() as u32 - 1);
        self.v.names.len() as u32 - 1
    }
    fn number(&mut self, i: usize) -> u32 {
        const DIGITS: [&str; 16] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15"];
        DIGITS.get(i).map_or(ANY, |d| self.name(d))
    }
    fn path(&mut self, p: &[u32]) -> u32 {
        if let Some(i) = self.paths.get(p) { return *i; }
        self.v.paths.push(p.to_vec());
        self.paths.insert(p.to_vec(), self.v.paths.len() as u32 - 1);
        self.v.paths.len() as u32 - 1
    }
    fn gap(&mut self, why: Why, span: Span) { let g = Gap { why, span, function: self.b.id }; if self.gaps.last() != Some(&g) { self.gaps.push(g); } }

    // ---- Execution order ----
    fn node(&mut self, span: Span, kind: NodeKind) -> u32 {
        let b = &mut self.b;
        let n = b.nodes.len() as u32;
        b.nodes.push((span, kind));
        b.sets.push(vec![]);
        for e in b.ends.drain(..) { b.edges.push(Edge { from: e.node, to: n, certain: e.certain, early: e.early, fact: e.fact }); }
        for (var, to, how, path) in b.waiting.drain(..) { b.reads.push(Read { var, node: n, before: 0, to, how, path }); }
        for p in b.fresh.drain(..) { let x = &mut self.v.places[p as usize].node; if *x == NONE { *x = n; } }
        b.ends = vec![End { node: n, certain: true, early: false, fact: 0 }];
        if std::mem::take(&mut b.fails) { self.jump(Jump::Fail, vec![End { node: n, certain: false, early: true, fact: 0 }], vec![]); }
        n
    }
    /// The node at hand, if just one runs before whatever comes next.
    fn here(&mut self, span: Span) -> u32 {
        match self.b.ends[..] { [End { node, certain: true, early: false, fact: 0 }] => node, _ => self.node(span, NodeKind::Step) }
    }
    /// Make sure that what was just evaluated has run in a node of its own.
    fn settle(&mut self, span: Span, kind: NodeKind) {
        if self.b.waiting.is_empty() && !self.b.fails && let [e] = self.b.ends[..] && e.certain && self.b.nodes[e.node as usize].0 == span && e.node > FAILED {
            let node = e.node;
            self.belong(node);
            return;
        }
        self.node(span, kind);
    }
    /// What was made since the last node belongs to this one.
    fn belong(&mut self, node: u32) { for p in std::mem::take(&mut self.b.fresh) { if self.v.places[p as usize].node == NONE { self.v.places[p as usize].node = node; self.v.late[p as usize] = true; } } }
    /// The node made last.
    fn last(&self) -> u32 { self.count() - 1 }
    fn connect(&mut self, ends: Ends, to: u32) { for e in ends { self.b.edges.push(Edge { from: e.node, to, certain: e.certain, early: e.early, fact: e.fact }); } }
    fn count(&self) -> u32 { self.b.nodes.len() as u32 }
    fn jump(&mut self, j: Jump, ends: Ends, values: Given) {
        if ends.is_empty() { return; }
        for i in (0..self.b.frames.len()).rev() {
            match &mut self.b.frames[i] {
                Frame::Finally { waiting } => {
                    match waiting.iter_mut().find(|w| w.0 == j) { Some(w) => { w.1.extend(ends); w.2.extend(values); } None => waiting.push((j, ends, values)) }
                    return;
                }
                Frame::Handler { ends: e, values: v } if j == Jump::Fail => { e.extend(ends); v.extend(values); return; }
                Frame::Loop { breaks, values: v, .. } | Frame::Leave { breaks, values: v, .. } if j == Jump::Break(i) => { breaks.extend(ends); v.extend(values); return; }
                Frame::Loop { continues, .. } if j == Jump::Continue(i) => { continues.extend(ends); return; }
                _ => {}
            }
        }
        if j == Jump::Fail { self.b.thrown.extend(values); }
        self.connect(ends, if j == Jump::Fail { FAILED } else { EXIT });
    }
    fn set(&mut self, var: u32, place: u32, span: Span, replaces: bool) {
        let node = self.here(span);
        if self.v.places[place as usize].node == NONE { self.v.places[place as usize].node = node; self.v.late[place as usize] = true; }
        self.b.sets[node as usize].push(Set { var, place });
        self.vars[var as usize].sets.push((self.b.id, place, replaces));
    }
    /// Read a variable as it is after everything the current node did so far.
    fn read_now(&mut self, var: u32, to: u32, how: How, path: u32, span: Span) {
        let node = self.here(span);
        let before = self.b.sets[node as usize].len() as u32;
        self.b.reads.push(Read { var, node, before, to, how, path });
    }
    /// Something may have changed what a variable holds, at `path` in it.
    fn touch(&mut self, var: u32, path: &[u32], by: u32, span: Span) -> u32 {
        if self.vars[var as usize].kind != Kind::Variable { return NONE; }
        let (j, path) = (self.joint(), self.path(path));
        self.read_now(var, j, How::Kept, 0, span);
        self.link(by, j, How::Call, path, false);
        self.set(var, j, span, false);
        j
    }

    // ---- The whole file ----
    fn file(mut self, tree: &Tree) -> FileFlow {
        let root = tree.root_node();
        let all = Span { start: 0, end: self.src.len() as u32 };
        self.functions.push(Function { span: all, name: None, parent: NONE, nodes: 0..0, parameters: vec![], this: NONE, left: vec![], copies: vec![], results: vec![], thrown: vec![], wrapped: false, facts: vec![] });
        self.nodes.push(vec![]);
        self.next.push(vec![]);
        self.asked.push(vec![]);
        // What models say of pairs is told by these.
        for n in ["0", "1"] { self.name(n); }
        self.open();
        self.whole(root);
        self.run(root);
        self.wind_up();
        self.close();
        let done = std::mem::replace(&mut self.b, body(0, all, 0));
        self.end(done);
        let open = self.share();

        // From here on nodes are numbered through the file.
        if root.has_error() { self.missing(root); }
        let mut nodes: Vec<Node> = vec![];
        let mut next: Vec<Next> = vec![];
        let (mut firsts, mut rank) = (vec![], vec![]);
        let mut holds: FxHashMap<u32, Holds> = Default::default();
        let mut passed: rustc_hash::FxHashSet<(u32, u32)> = Default::default();
        for (f, (n, e)) in self.nodes.iter().zip(&self.next).enumerate() {
            let first = nodes.len() as u32;
            firsts.push(first);
            nodes.extend(n);
            self.functions[f].nodes = first..nodes.len() as u32;
            next.extend(e.iter().map(|e| Next { from: e.from + first, to: e.to + first, certain: e.certain }));
            let pairs: Vec<(u32, u32)> = e.iter().map(|e| (e.from, e.to)).collect();
            let times = times(n.len(), &pairs);
            let vars = &self.vars;
            let known = |i: u32| { let v = &vars[i as usize]; Variable { owner: v.owner, pointed: v.pointed, sets: &v.sets } };
            let crate::facts::Found { facts, at, tested } = crate::facts::find(f as u32, n.len(), e, &self.asked[f], &self.functions[f].parameters, &times, &self.v, &known);
            self.functions[f].facts = facts;
            passed.extend(tested.into_iter().map(|(n, var)| (n + first, var)));
            holds.extend(at.into_iter().map(|(n, h)| (n + first, h)));
            let first = self.v.spans.last().map_or(1, |s| s.1 + 2);
            self.v.spans.push((first, first + 2 * n.len() as u32 + 2));
            self.v.time.extend(times.into_iter().map(|(t, again)| (first + 2 * t, again)));
            let mut own = vec![0u8; n.len()];
            for usual in [false, true] {
                let mut todo = vec![ENTRY];
                while let Some(n) = todo.pop() {
                    if std::mem::replace(&mut own[n as usize], 1 + usual as u8) > usual as u8 { continue; }
                    let a = e.partition_point(|e| e.from < n);
                    todo.extend(e[a..].iter().take_while(|e| e.from == n).filter(|e| !e.early || e.certain || !usual).map(|e| e.to));
                }
            }
            rank.extend(own);
            self.v.home.extend(std::iter::repeat_n(f as u32, n.len()));
        }
        next.sort_unstable_by_key(|e| (e.from, e.to, !e.certain));
        next.dedup_by_key(|e| (e.from, e.to));
        for (p, f) in self.v.places.iter_mut().zip(&self.v.owner) { if p.node != NONE { p.node += firsts[*f as usize]; } }
        if !passed.is_empty() { let v = &mut self.v; for l in &mut v.links { if l.to != NONE && v.places[l.to as usize].node != NONE && passed.contains(&(v.places[l.to as usize].node, v.root[l.to as usize])) { l.certain = false; } } }
        self.v.counts = self.w.flow.counts.iter().filter_map(|(n, all)| Some((*self.names.get(n)?, *all))).collect();
        self.v.seal();
        self.other_names(&open);
        let v = &mut self.v;
        v.index = Some(Laminar::new(v.places.iter().enumerate().filter(|(_, p)| p.span != HIDDEN).map(|(i, p)| (p.span, i as u32)).collect()));
        for f in &mut self.functions { for p in &mut f.parameters { if v.places[p.place as usize].span == HIDDEN { f.this = p.place; p.place = NONE; } } }
        self.arguments.retain(|a| a.place != NONE);
        self.outside.sort_unstable();
        let mut sets: Vec<(u32, u32)> = self.vars.iter().enumerate().filter(|(_, v)| v.owner == 0 && v.kind != Kind::Outside).flat_map(|(i, v)| v.sets.iter().map(move |s| (s.1, i as u32))).collect();
        sets.sort_unstable();
        sets.dedup();
        let spans = Laminar::new(nodes.iter().enumerate().filter(|(_, n)| !matches!(n.kind, NodeKind::Exit | NodeKind::Failed) && n.span.start < n.span.end).map(|(i, n)| (n.span, i as u32)).collect());
        let mut ruled = vec![0u64; holds.keys().max().map_or(0, |n| *n as usize / 64 + 1)];
        for n in holds.keys() { ruled[*n as usize / 64] |= 1 << (n % 64); }
        self.v.trim();
        nodes.shrink_to_fit();
        next.shrink_to_fit();
        sets.shrink_to_fit();
        self.functions.shrink_to_fit();
        self.arguments.shrink_to_fit();
        self.calls.shrink_to_fit();
        self.touches.shrink_to_fit();
        self.outside.shrink_to_fit();
        FileFlow { bounds: self.bounds, rank, ruled, holds, functions: self.functions, nodes, next, arguments: self.arguments, calls: self.calls, touches: self.touches, gaps: self.gaps, outside: self.outside, sets, values: self.v, spans }
    }
    /// Words the parser had to make up, wherever they stand.
    fn missing(&mut self, root: Syn) {
        let mut c = root.walk();
        loop {
            let n = c.node();
            if n.is_missing() {
                let span = self.span(n);
                let function = self.functions.iter().enumerate().filter(|(_, f)| f.span.contains(&span)).min_by_key(|(_, f)| f.span.end - f.span.start).map_or(0, |f| f.0 as u32);
                let g = Gap { why: Why::Syntax, span, function };
                if !self.gaps.contains(&g) { self.gaps.push(g); }
            }
            if n.has_error() && c.goto_first_child() { continue; }
            while !c.goto_next_sibling() { if !c.goto_parent() { return; } }
        }
    }
    /// Variables that several functions use. When those run is not known, so
    /// any value one of them sets can be there whenever another looks. Only a
    /// variable that is set once has a certain value.
    /// Returns where the values of names from outside the file come in.
    fn share(&mut self) -> Vec<u32> {
        let mut open = vec![];
        let mut others: FxHashMap<(u32, u32), u32> = Default::default();
        for (var, at) in std::mem::take(&mut self.start) {
            if self.vars[var as usize].kind == Kind::Outside { open.push(at); }
            let sets = std::mem::take(&mut self.vars[var as usize].sets);
            let once = sets.iter().filter(|s| s.2).count() == 1 && self.vars[var as usize].kind != Kind::Outside;
            for (_, p, replaces) in &sets { self.link(*p, at, How::Outer, 0, once && *replaces); }
            self.vars[var as usize].sets = sets;
        }
        self.v.root = vec![NONE; self.v.places.len()];
        for u in std::mem::take(&mut self.uses) {
            self.v.root[u.to as usize] = u.var;
            let var = &self.vars[u.var as usize];
            let links = u.first as usize..u.end as usize;
            if var.pointed { for l in &mut self.v.links[links.clone()] { l.certain = false; } }
            if !var.shared { continue; }
            let once = var.sets.iter().filter(|s| s.2).count() == 1;
            let from: Vec<u32> = match others.get(&(u.var, u.function)) { Some(_) => vec![], None => var.sets.iter().filter(|s| s.0 != u.function && !(once && s.2)).map(|s| s.1).collect() };
            let foreign = match others.get(&(u.var, u.function)) { Some(p) => *p, None => {
                let p = if from.is_empty() { NONE } else { self.v.add(HIDDEN, NONE, 0) };
                for f in from { self.link(f, p, How::Outer, 0, false); }
                others.insert((u.var, u.function), p);
                p
            } };
            if foreign == NONE { continue; }
            for l in &mut self.v.links[links] { if !once { l.certain = false; } else if l.how == How::Same { l.how = How::Kept; } }
            self.link(foreign, u.to, How::Outer, 0, false);
        }
        open
    }
}
