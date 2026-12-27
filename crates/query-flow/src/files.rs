//! The flow of each file, and how it meets the graph: which function of the
//! file is which in the graph, and what its calls call.

use crate::stored::Stored;
use crate::models::{End, Flow, Model, Models, Of};
use aperture_flow::{Back, ANY, Argument, FileFlow, Held, NONE, Position, analyze};
use aperture_model::*;
use aperture_module_api::{FactsView, is_generated};
use aperture_syntax_kit::packed;
use aperture_query::vocabulary::{Setting, callable, is_type, shorten};
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::cell::RefCell;
use std::sync::{Arc, Mutex, OnceLock};

/// The places of a function, of its object, and of what it is given already.
pub struct Bound { pub function: u32, pub object: Option<u32>, pub given: Vec<(u32, Position)>, /// How many of those are told by their order.
    pub first: u32 }
/// What a model says of one value: where it goes, and under which names.
pub struct Move { pub to: To, take: Take, put: Vec<u32>, sure: bool }
#[derive(Clone, Copy)]
enum Take { Parts(u8, bool), Everything, /// What has a number, or all.
    Items, /// The value of each pair, where this is the name of the second.
    Pairs(u32), /// The one of this name.
    Named(u32) }
pub enum To { Place(u32), /// A parameter of the functions that the argument at this place names.
    Enters { site: u32, given: u32, nth: u32 } }
impl Move {
    /// If it goes on only when a value is this name: the place of the value,
    /// and the name.
    pub fn asks(&self, h: Held) -> Option<(u32, u32)> { let Take::Named(k) = self.take else { return None }; Some((Held::said_by(k)?, *h.names().first().filter(|n| **n != ANY)?)) }
    /// With the names that values say looked up.
    pub fn held(&self, h: Held, f: &File, said: &dyn Fn(u32) -> u32) -> Option<(Held, bool)> {
        let (names, sure) = match self.take {
            Take::Everything => (&[][..], true),
            Take::Items => match h.names().split_first() {
                Some((n, rest)) if *n == ANY || f.text_of(*n).bytes().all(|b| b.is_ascii_digit()) => (rest, *n != ANY),
                _ => (h.names(), true),
            },
            Take::Pairs(value) => match h.names() {
                [_, n, rest @ ..] if *n == value || *n == ANY => (rest, false),
                [_, _, ..] => return None,
                _ => (&[][..], false),
            },
            Take::Parts(n, all) => (h.names().get(n as usize..).unwrap_or(&[]), all),
            Take::Named(k) => { let k = said(k); match h.names().split_first() {
                None => (&[][..], !h.open()),
                Some((n, rest)) if *n == k || *n == ANY || k == ANY => (rest, *n == k && k != ANY),
                Some(_) => return None,
            } }
        };
        let open = h.open() && !matches!(self.take, Take::Everything);
        Some((h.with(&self.put.iter().map(|n| said(*n)).chain(names.iter().copied()).collect::<Vec<_>>(), open), sure && self.sure))
    }
}
pub struct File {
    back: OnceLock<Back>,
    /// Places by where they end.
    ends: OnceLock<FxHashMap<u32, Vec<u32>>>,
    pub flow: Arc<FileFlow>,
    /// One bit for each place, see `stops_at`.
    stops: Vec<u64>,
    /// What whoever gets an answer from it should know.
    notes: Vec<String>,
    pub src: Arc<str>,
    lines: Vec<u32>,
    names: FxHashMap<String, u32>,
    /// The function in the graph for each one of the flow, and the reverse.
    pub node: Vec<Option<u32>>, pub of: FxHashMap<u32, u32>,
    /// What each call calls, in the order of `flow.calls`, and whether that is
    /// certain and all.
    pub targets: Vec<(Vec<(u32, bool)>, bool)>,
    /// Calls by the end of what they call.
    pub called_at: FxHashMap<u32, u32>, /// Calls of a constructor that the graph has no edge for: `super(…)`.
    pub unnamed: Vec<u32>,
    pub arguments: FxHashMap<u32, Vec<u32>>,
    /// Functions that give back what is at a place, or leave it in what came in.
    pub results: FxHashMap<u32, Vec<(u32, bool)>>, pub left: FxHashMap<u32, Vec<(u32, u32)>>,
    /// The call whose result a place is, and what each changes, by the call.
    pub call_of: FxHashMap<u32, u32>, pub touches: FxHashMap<u32, Vec<u32>>, sites: FxHashMap<Span, u32>, /// The arguments of each call: from where on in a list, and that list.
    of_call: (Vec<u32>, Vec<u32>),
    /// By place, what models say of it; by call, what they say of what comes
    /// back from the functions that arguments name.
    pub moves: FxHashMap<u32, Vec<Move>>, pub returns: FxHashMap<u32, Vec<(u32, Move)>>,
    /// Calls whose object keeps only what a model says.
    pub modelled: FxHashSet<u32>,
    /// Calls that hand their object to a function of another name:
    /// `a.into()` for `B::from(a)`.
    pub handed: FxHashSet<u32>,
    /// Joints behind a call that may have replaced something in what it was
    /// given: its number, that of the touch, and what a model says is gone.
    pub over: FxHashMap<u32, (u32, u32, Vec<Vec<u32>>)>,
    /// Calls that give back just what is at a place.
    pub same: FxHashMap<u32, u32>,
    /// Calls that give back a function with some of its arguments.
    pub bound: FxHashMap<u32, Bound>,
    /// Variables of the file that others use.
    pub shared: Vec<Shared>,
    /// Those that get a value at a place, or change there.
    pub shares: FxHashMap<u32, Vec<u32>>,
    /// The functions that share an object with each one: the methods of its type.
    peers: (FxHashMap<u32, u32>, Vec<Vec<u32>>),
    /// Arguments of calls that are known, so that nothing about them is guessed.
    known: FxHashSet<(u32, u32)>,
}
/// `uses` are outside of the file, each with whether it is certain. `fixed`:
/// nothing changes it.
pub struct Shared { pub around: Span, pub name: String, pub fixed: bool, pub uses: Vec<(u32, Span, bool)> }
impl File {
    /// The way back from each place, made when it is first asked for.
    pub fn back(&self) -> &Back { self.back.get_or_init(|| self.flow.backward()) }
    /// The methods of the type that a function is a method of.
    pub fn peers(&self, node: u32) -> &[u32] { self.peers.0.get(&node).map_or(&[], |i| &self.peers.1[*i as usize]) }
    /// Is this guess about a call one that is made better elsewhere? Those are
    /// what a known call gives back, and what any call changes.
    pub fn settled(&self, from: u32, to: u32) -> bool { self.known.contains(&(from, to)) || self.call_of.contains_key(&from) && self.flow.place(to).span.start == NONE }
    /// The call at `to`, if what is at `from` is an argument of it or what it
    /// calls.
    pub fn goes_into(&self, from: u32, to: u32) -> Option<u32> {
        let c = *self.call_of.get(&to)?;
        let site = self.flow.calls[c as usize];
        (self.flow.place(from).span == site.callee || self.arguments.get(&from).into_iter().flatten().any(|a| self.flow.arguments[*a as usize].call == site.call)).then_some(c)
    }
    /// The places of a name, which may be the last part of `module.name`.
    pub fn places_of(&self, name: Span) -> Vec<u32> {
        let v = self.flow.places_at(name);
        if !v.is_empty() { return v; }
        let ends = self.ends.get_or_init(|| { let mut m: FxHashMap<u32, Vec<u32>> = FxHashMap::default(); for (i, p) in self.flow.places() { m.entry(p.span.end).or_default().push(i); } m });
        ends.get(&name.end).into_iter().flatten().copied().filter(|p| self.flow.place(*p).span.start < name.start).collect()
    }
    /// Where a step inside the file ends though there is no code: more is
    /// known of what comes next.
    pub fn stops_at(&self, p: u32, held: &Held) -> bool {
        self.stops[p as usize / 64] >> (p % 64) & 1 != 0 && (self.left.contains_key(&p) || self.shares.contains_key(&p) || self.may_go(p, held))
    }
    /// Can the call before a joint have replaced what is held there? Of many
    /// joints few are about it, so a walk goes on past the others.
    pub fn may_go(&self, joint: u32, held: &Held) -> bool {
        self.over.get(&joint).is_some_and(|(_, t, gone)| { let path = &self.flow.touches[*t as usize].path; (!held.names().is_empty() || gone.iter().any(|g| g.is_empty())) && held.names().starts_with(path) && !path.contains(&ANY) })
    }
    /// A name, if it is one of this file.
    pub fn text_of(&self, n: u32) -> &str { if Held::theirs(n).is_some() { "" } else { self.flow.name(n) } }
    /// What a call is given, in the order it is written.
    pub fn arguments_of(&self, c: u32) -> impl Iterator<Item = &Argument> {
        let ((first, list), i) = (&self.of_call, self.sites[&self.flow.calls[c as usize].call] as usize);
        list[first[i] as usize..first[i + 1] as usize].iter().map(|a| &self.flow.arguments[*a as usize])
    }
    pub fn site(&self, call: Span) -> Option<u32> { self.sites.get(&call).copied() }
    pub fn named(&self, n: &str) -> Option<u32> { self.names.get(n).copied() }
    pub fn line(&self, at: u32) -> usize { self.lines.partition_point(|l| *l <= at) }
    pub fn text(&self, s: Span) -> &str { s.text(&self.src) }
}

/// What is worked out once for a state of the project.
#[derive(Default)]
pub struct Project { all: Mutex<FxHashMap<u32, Option<Arc<File>>>>, groups: OnceLock<FxHashMap<u32, u32>>, models: Mutex<FxHashMap<&'static str, Arc<(Models, Vec<String>)>>>, pub stored: OnceLock<Arc<Stored>> }
/// The flow of each file as it was last, with its text. Edits elsewhere do not
/// change it.
#[derive(Default)]
struct Flows(Mutex<FxHashMap<String, (BlobId, Option<Arc<FileFlow>>)>>);
/// A file as it is now, its flow if it is code, and whether the index is about
/// this text.
type Text = (String, Option<Arc<FileFlow>>, bool);
/// The files as one question sees them.
pub struct Files { seen: RefCell<FxHashMap<u32, Option<Arc<File>>>>, pub project: Arc<Project>, flows: Arc<Flows> }
impl Files {
    pub fn new(s: &Setting) -> Files {
        // Without a graph there would be no setting.
        Files { seen: Default::default(), project: s.cx.kept("flow of the project", || Ok(Project::default())).unwrap_or_default(), flows: s.cx.kept_by_content("flow of files").unwrap_or_default() }
    }
    /// `file` as a position in the graph. `None` if it has no code.
    pub fn get(&self, s: &Setting, file: u32) -> Option<Arc<File>> {
        if let Some(f) = self.seen.borrow().get(&file) { return f.clone(); }
        let old = self.project.all.lock().unwrap().get(&file).cloned();
        let f = old.unwrap_or_else(|| { let text = s.node(file).and_then(|n| s.cx.files.source_now(n.path())); self.meet(s, file, text.and_then(|t| self.flow(s, file, t))) });
        self.see(s, file, f)
    }
    fn see(&self, s: &Setting, file: u32, f: Option<Arc<File>>) -> Option<Arc<File>> {
        self.seen.borrow_mut().entry(file).or_insert_with(|| { for n in f.iter().flat_map(|f| &f.notes) { s.note(n.clone()); }
            if f.is_none() && s.node(file).is_some_and(|n| is_generated(&n)) && s.source(file).is_some_and(|x| packed(&x, s.cx.files.limits())) { s.note("What a bundler put together counts as code from outside; `packed_line` under [limits] says what that is.".into()); }
            f }).clone()
    }
    fn flow(&self, s: &Setting, file: u32, src: (String, bool)) -> Option<Text> { flow_of(&self.flows, s.cx.files, s.node(file)?.path(), src) }
    fn meet(&self, s: &Setting, file: u32, x: Option<Text>) -> Option<Arc<File>> {
        let (src, flow, indexed) = x?;
        let f = flow.and_then(|flow| {
            let models = self.models(s, file);
            let mut f = meet(s, file, src.into(), flow, self.groups(s), &*s.cx.dispatch().ok()?, &models.0)?;
            f.notes.extend(models.1.iter().cloned());
            Some(Arc::new(f))
        });
        // Else the next question may find the text that the graph is about.
        if indexed { self.project.all.lock().unwrap().insert(file, f.clone()); }
        f
    }
    /// Is everything that this question saw what the index is about?
    pub fn settled(&self) -> bool { let all = self.project.all.lock().unwrap(); self.seen.borrow().keys().all(|f| all.contains_key(f)) }
    fn models(&self, s: &Setting, file: u32) -> Arc<(Models, Vec<String>)> {
        let path = s.node(file).map_or("", |n| n.path());
        let (Some(l), Some(v)) = (s.cx.files.language(path), s.cx.files.vocabulary(path)) else { return Default::default() };
        self.project.models.lock().unwrap().entry(l).or_insert_with(|| {
            let mut m = Models::default();
            let own = m.read(v.models);
            assert!(own.is_empty(), "models of {l}: {own:?}");
            let bad = s.cx.config.models.get(l).map(|t| m.read(t)).unwrap_or_default();
            (m, bad.into_iter().map(|e| format!("In `[models]` of aperture.toml, {l}, {e}.")).collect()).into()
        }).clone()
    }
    
    /// Files that imports join, whichever way: a program has some of these.
    pub fn groups(&self, s: &Setting) -> &FxHashMap<u32, u32> {
        self.project.groups.get_or_init(|| {
            let g = &s.graph;
            let mut near: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
            for (i, n) in g.files() { for (e, _) in g.inc(i) { if e.kind == EdgeKind::Imports && let Some(f) = s.around.file(e.path()) && *e.path() != *n.path() { near.entry(i as u32).or_default().push(f); near.entry(f).or_default().push(i as u32); } } }
            let mut out: FxHashMap<u32, u32> = FxHashMap::default();
            for (i, _) in g.files() {
                let mut todo = vec![i as u32];
                while let Some(f) = todo.pop() { if out.contains_key(&f) { continue; } out.insert(f, i as u32); todo.extend(near.get(&f).into_iter().flatten()); }
            }
            out
        })
    }
    /// Every file of the project.
    pub fn every(&self, s: &Setting) -> Vec<(u32, Arc<File>)> {
        let work: Vec<(u32, &str)> = { let have = self.project.all.lock().unwrap(); s.graph.files().map(|f| f.0 as u32).filter(|f| !have.contains_key(f)).filter_map(|f| Some((f, s.node(f)?.path()))).collect() };
        let (view, flows) = (s.cx.files, &*self.flows);
        let step = s.cx.progress.step("follow values, by file", work.len());
        let made: Vec<_> = work.par_iter().filter(|_| step.next()).map(|(f, path)| (*f, view.source_now(path).and_then(|src| flow_of(flows, view, path, src)))).collect();
        drop(step);
        for (f, x) in made { if s.cx.progress.over() { break; } let x = self.meet(s, f, x); self.see(s, f, x); }
        s.graph.files().filter_map(|f| Some((f.0 as u32, self.get(s, f.0 as u32)?))).collect()
    }
}
fn flow_of(flows: &Flows, view: &dyn FactsView, path: &str, (src, indexed): (String, bool)) -> Option<Text> {
    let blob = BlobId::of(src.as_bytes());
    let old = flows.0.lock().unwrap().get(path).filter(|x| x.0 == blob).map(|x| x.1.clone());
    let f = old.unwrap_or_else(|| { let f = flow(view, path, &src).map(Arc::new); flows.0.lock().unwrap().insert(path.into(), (blob, f.clone())); f });
    Some((src, f, indexed))
}

pub(crate) const BASES: Limit = Limit::new("base_types", 8, "Base types, one after another, in which data flow looks for a constructor or for fields that a type inherits.").within(1, 1_000);
/// What runs when an object of a class is made, own or inherited.
fn constructors(g: &CodeGraph, class: usize, most: usize) -> Vec<usize> { let mut at = class; for _ in 0..most { let v = own_constructors(g, at); if !v.is_empty() { return v; } let Some(up) = g.out(at).filter(|(e, _)| e.kind == EdgeKind::Extends).find_map(|(e, _)| g.idx(e.dst())) else { break }; at = up; } vec![] }
fn own_constructors(g: &CodeGraph, class: usize) -> Vec<usize> { g.out(class).filter(|(e, _)| e.kind == EdgeKind::Contains).filter_map(|(e, _)| g.idx(e.dst())).filter(|t| SymbolKind::parse(g.at(*t).sub()) == Some(SymbolKind::Constructor)).collect() }
fn flow(view: &dyn FactsView, path: &str, src: &str) -> Option<FileFlow> {
    if packed(src, view.limits()) { return None; }
    let words = view.vocabulary(path)?;
    let tree = view.parse(path, src)?;
    let reparse = |code: &str| view.opaque(path)?.1.iter().find_map(|(a, b)| { let s = format!("{a}{code}{b}"); let t = view.parse(path, &s).filter(aperture_module_api::is_whole)?; Some((s, t, a.len())) });
    Some(analyze(src, &tree, words, &reparse, view.limits()))
}
fn meet(s: &Setting, file: u32, src: Arc<str>, flow: Arc<FileFlow>, groups: &FxHashMap<u32, u32>, kin: &Dispatch, models: &Models) -> Option<File> {
    let path = &s.node(file)?.path();
    let mut notes = vec![];
    if !flow.gaps.is_empty() { notes.push(format!("{path} has code that cannot be followed ({}), so paths there may be missing.", flow.gaps.len())); }
    let g = &s.graph;
    let mut node = vec![None; flow.functions.len()];
    let mut of = FxHashMap::default();
    let mut callables: Vec<u32> = s.nodes_in(file).filter(|i| callable(&g.at(*i as usize))).collect();
    callables.sort_by_key(|i| { let n = g.at(*i as usize); n.end - n.start });
    for i in callables {
        let n = &g.at(i as usize);
        // What stands for a function in the graph can take in its whole
        // definition: `const f = () => …`.
        let around = Span { start: n.start, end: n.end };
        let best = flow.functions.iter().enumerate().skip(1).filter(|(k, f)| node[*k].is_none() && around.contains(&f.span)).max_by_key(|(_, f)| f.span.end - f.span.start);
        if let Some((k, _)) = best { node[k] = Some(i); of.insert(i, k as u32); }
    }
    let mut receivers: FxHashMap<Span, u32> = FxHashMap::default();
    for a in &flow.arguments { if a.position == Position::Receiver { receivers.insert(a.call, a.place); } }
    // `cls(…)` in a method that has the class as its object makes one, or one
    // of a type below it.
    let base = s.cx.files.vocabulary(path).map_or("", |v| v.flow.base);
    let own = |c: &aperture_flow::Site| -> Option<(usize, bool)> {
        let f = flow.function_at(c.callee) as usize;
        let callee = c.callee.text(&src);
        let class = || g.inc(node[f]? as usize).filter(|(e, _)| e.kind == EdgeKind::Contains).find_map(|(e, _)| g.idx(e.src()).filter(|t| is_type(&g.at(*t))));
        // `super(…)` runs the constructor of the type above.
        if !base.is_empty() && callee == base { return g.out(class()?).find(|(e, _)| e.kind == EdgeKind::Extends).and_then(|(e, _)| Some((g.idx(e.dst())?, e.confidence() > Confidence::Heuristic))); }
        let of = flow.functions[f].parameters.iter().find(|p| p.position == Position::Receiver && p.place != NONE)?;
        let name = flow.place(of.place).span.text(&src);
        if name != callee || s.cx.files.semantics(g.at(node[f]? as usize).lang()).instance.contains(&name) { return None; }
        let class = class()?;
        Some((class, !g.inc(class).any(|(e, _)| e.kind == EdgeKind::Extends)))
    };
    let mut unnamed = vec![];
    let targets: Vec<(Vec<(u32, bool)>, bool)> = flow.calls.iter().enumerate().map(|(i, c)| {
        let own = own(c);
        if own.is_some() { unnamed.push(i as u32); }
        let mut v: Vec<(u32, bool)> = own.map_or(vec![], |(t, sure)| constructors(g, t, s.cx.limit(&BASES)).into_iter().map(|t| (t as u32, sure)).collect());
        // `JSON.parse` is no `parse` of the project.
        let foreign = receivers.get(&c.call).is_some_and(|p| flow.outside.binary_search(p).is_ok() && s.uses_ending(file, flow.place(*p).span.end).is_empty());
        for e in s.uses_ending(file, c.callee.end) {
            let Some(t) = g.idx(e.dst()).filter(|_| e.kind == EdgeKind::Calls) else { continue };
            let sure = e.confidence() > Confidence::Heuristic;
            // One of the same name may be meant only if the two can be in one
            // program.
            if !sure && (foreign || s.around.file(g.at(t).path()).is_none_or(|f| groups.get(&f) != groups.get(&file))) { continue; }
            // To call a class is to call what makes its objects.
            let made: Vec<usize> = if is_type(&g.at(t)) { constructors(g, t, s.cx.limit(&BASES)) } else { vec![t] };
            for t in made { if callable(&g.at(t)) && !v.iter().any(|x| x.0 == t as u32) { v.push((t as u32, sure)); } }
        }
        // What is written down is not always what runs: a method that others
        // carry out or replace may be any of theirs.
        for i in 0..v.len() { for t in kin.below(v[i].0 as usize) { if !v.iter().any(|x| x.0 == t as u32) { v.push((t as u32, false)); } } }
        let all = v.len() == 1 && v[0].1;
        (v, all)
    }).collect();
    let mut arguments: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
    for (i, a) in flow.arguments.iter().enumerate() { arguments.entry(a.place).or_default().push(i as u32); }
    let (mut results, mut left): (FxHashMap<u32, Vec<_>>, FxHashMap<u32, Vec<_>>) = Default::default();
    for (i, f) in flow.functions.iter().enumerate().skip(1) {
        for (p, sure) in &f.results { results.entry(*p).or_default().push((i as u32, *sure)); }
        for (came, j) in &f.left { left.entry(*j).or_default().push((i as u32, *came)); }
    }
    let made: FxHashSet<Span> = flow.functions.iter().skip(1).map(|f| f.span).collect();
    let mut known = FxHashSet::default();
    let mut by: FxHashMap<Span, Vec<u32>> = FxHashMap::default();
    for a in &flow.arguments { by.entry(a.call).or_default().push(a.place); }
    for (c, (to, _)) in flow.calls.iter().zip(&targets) {
        let given = by.remove(&c.call).unwrap_or_default();
        // A function written as an argument gets its values from the call.
        // Where the project has something that may be meant, that is a better
        // guess than that an unknown call gives back what it gets.
        // Once it is sure what is called, how it gets them is known too.
        if to.is_empty() || !to.iter().any(|t| t.1) && given.iter().any(|p| *p != NONE && made.contains(&flow.place(*p).span)) { continue; }
        known.extend(given.into_iter().chain(flow.places_at(c.callee)).map(|p| (p, c.place)));
    }
    let facts = s.cx.files.facts(path);
    let mut given: FxHashMap<Span, Vec<&Argument>> = FxHashMap::default();
    for a in &flow.arguments { given.entry(a.call).or_default().push(a); }
    let mut made_at: FxHashMap<Span, u32> = FxHashMap::default();
    for (i, f) in flow.functions.iter().enumerate().skip(1) { made_at.insert(f.span, i as u32); }
    let (back, mut handed) = (OnceLock::new(), FxHashSet::default());
    let none = |p: u32| models.find(crate::models::last(&flow.place(p).span.text(&src).replace("::", ".")), None, true).is_some_and(|m| m.flows.is_empty() && m.binds.is_none());
    let unseen = |p: u32| (flow.outside.binary_search(&p).is_ok() || back.get_or_init(|| flow.backward()).is_start(p)) && !none(p) && !made_at.contains_key(&flow.place(p).span) && !s.uses_ending(file, flow.place(p).span.end).iter().any(|e| e.kind.is_use() && g.idx(e.dst()).is_some_and(|t| callable(&g.at(t))));
    let mut said = Said { flow: &flow, back: &back, unseen: &unseen, made: &made_at, moves: Default::default(), returns: Default::default(), modelled: Default::default(), bound: Default::default(), gone: Default::default(), same: Default::default() };
    for (i, (c, (to, _))) in flow.calls.iter().zip(&targets).enumerate() {
        let args = given.get(&c.call).map_or(&[][..], |v| v);
        // What the project itself defines needs no model.
        if to.iter().any(|t| t.1) {
            if let ([a], [callee]) = (args, &flow.places_at(c.callee)[..]) && a.position == Position::Receiver && a.place != NONE && to.iter().all(|t| { let n = &g.at(t.0 as usize); SymbolKind::parse(n.sub()) == Some(SymbolKind::Method) && !c.callee.text(&src).ends_with(n.name()) }) {
                handed.insert(i as u32);
                said.moves.entry(a.place).or_default().push(Move { to: To::Enters { site: i as u32, given: *callee, nth: 1 }, take: Take::Parts(0, true), put: vec![], sure: true });
            }
            continue;
        }
        if to.is_empty() && let Some((fields, sure)) = record(s, class_called(s, file, c.callee.end).map(|t| (t, true)).or_else(|| own(c).filter(|_| c.callee.text(&src) != base))) { said.fields(i as u32, &fields, sure, args, &mut known); continue; }
        // `Kind::One(x)` and `Wrap(x)`: a struct or a variant that is called
        // wraps what it is given. Of several values it is not said here which
        // is where, so that stays a guess.
        if to.is_empty() && let [a] = args && a.place != NONE && a.position == Position::At(0) && s.uses_ending(file, c.callee.end).iter().any(|e| e.kind.is_use() && e.confidence() > Confidence::Heuristic && g.idx(e.dst()).is_some_and(|t| matches!(SymbolKind::parse(g.at(t).sub()), Some(SymbolKind::Struct | SymbolKind::EnumMember)))) {
            known.insert((a.place, c.place));
            said.moves.entry(a.place).or_default().push(Move { to: To::Place(c.place), take: Take::Parts(0, true), put: vec![], sure: true });
            said.modelled.insert(i as u32);
            continue;
        }
        let callee: String = c.callee.text(&src).replace("::", ".").chars().filter(|c| !c.is_whitespace() && !matches!(c, '?' | '!')).collect();
        let callee = callee.split('<').next().unwrap_or("");
        let object = args.iter().find(|a| a.position == Position::Receiver);
        let whole = imported(facts.as_deref(), callee).or_else(|| {
            // A name that everyone knows, unless something here is called so.
            let root = callee.split('.').next().unwrap_or("");
            let end = c.callee.start + root.len() as u32;
            (s.uses_ending(file, end).is_empty() && object.is_none_or(|o| flow.outside.binary_search(&o.place).is_ok())).then(|| callee.to_string())
        });
        let Some(m) = models.find(crate::models::last(callee), whole.as_deref(), object.is_some()) else { continue };
        said.of(&src, i as u32, m, args, to.is_empty(), &mut known);
    }
    let Said { moves, returns, modelled, bound, mut gone, same, .. } = said;
    let mut touches: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
    for (i, t) in flow.touches.iter().enumerate() { touches.entry(t.call).or_default().push(i as u32); }
    let call_of = flow.calls.iter().enumerate().map(|(i, c)| (c.place, i as u32)).collect();
    let call_of: FxHashMap<u32, u32> = call_of;
    let mut over = FxHashMap::default();
    for (i, t) in flow.touches.iter().enumerate().filter(|(_, t)| t.exact && t.inside.is_empty()) {
        let Some(c) = call_of.get(&t.call) else { continue };
        let gone = gone.remove(&(*c, t.given)).unwrap_or_default();
        if targets[*c as usize].1 || !gone.is_empty() { over.insert(t.to, (*c, i as u32, gone)); }
    }
    let sites: FxHashMap<Span, u32> = flow.calls.iter().enumerate().map(|(i, c)| (c.call, i as u32)).collect();
    let mut list: Vec<(u32, u32)> = flow.arguments.iter().enumerate().filter_map(|(i, a)| Some((*sites.get(&a.call)?, i as u32))).collect();
    list.sort_unstable();
    let of_call = ((0..=flow.calls.len() as u32).map(|c| list.partition_point(|x| x.0 < c) as u32).collect(), list.into_iter().map(|x| x.1).collect());
    let names = flow.names().iter().enumerate().map(|(i, n)| (n.clone(), i as u32)).collect();
    let called_at = flow.calls.iter().enumerate().map(|(i, c)| (c.callee.end, i as u32)).collect();
    let lines = std::iter::once(0).chain(src.bytes().enumerate().filter(|b| b.1 == b'\n').map(|(i, _)| i as u32 + 1)).collect();
    let ((shared, shares), peers) = (shared(s, file, &src, &flow, &of), peers(s, file, &of));
    let mut stops = vec![0u64; flow.len() / 64 + 1];
    for p in left.keys().chain(shares.keys()).chain(over.keys()) { stops[*p as usize / 64] |= 1 << (p % 64); }
    Some(File { stops, back, ends: OnceLock::new(), notes, shared, shares, peers, moves, returns, modelled, handed, over, same, bound, call_of, touches, sites, of_call, lines, names, node, of, targets, called_at, unnamed, arguments, results, left, known, src, flow })
}
fn shared(s: &Setting, file: u32, src: &str, flow: &FileFlow, of: &FxHashMap<u32, u32>) -> (Vec<Shared>, FxHashMap<u32, Vec<u32>>) {
    let g = &s.graph;
    let (mut out, mut set): (Vec<Shared>, FxHashMap<u32, Vec<u32>>) = Default::default();
    for i in s.nodes_in(file) {
        let n = g.at(i as usize);
        let uses = || g.inc(i as usize).filter(|(e, _)| e.kind.is_use() && *e.path() != *n.path());
        if n.kind != NodeKind::Symbol || uses().next().is_none() || is_type(&n) || callable(&n) && !of.get(&i).is_some_and(|k| flow.functions[*k as usize].wrapped) { continue; }
        let uses = uses().filter_map(|(e, _)| Some((s.around.file(e.path())?, Span { start: e.start, end: e.end }, e.confidence() > Confidence::Heuristic))).collect();
        let around = Span { start: n.start, end: n.end };
        let mut vars: Vec<u32> = flow.sets.iter().filter(|(p, _)| { let s = flow.place(*p).span; around.contains(&s) && s.text(src) == n.name() }).map(|s| s.1).collect();
        vars.sort_unstable();
        vars.dedup();
        for (p, v) in &flow.sets { if vars.contains(v) { set.entry(*p).or_default().push(out.len() as u32); } }
        out.push(Shared { around, name: n.name().to_string(), fixed: !g.inc(i as usize).any(|(e, _)| e.kind == EdgeKind::Writes), uses });
    }
    (out, set)
}
fn peers(s: &Setting, file: u32, of: &FxHashMap<u32, u32>) -> (FxHashMap<u32, u32>, Vec<Vec<u32>>) {
    let g = &s.graph;
    let types: Vec<&str> = s.nodes_in(file).map(|i| g.at(i as usize)).filter(|n| is_type(n)).map(|n| n.name()).collect();
    let (mut at, mut all, mut homes): (FxHashMap<u32, u32>, Vec<Vec<u32>>, FxHashMap<&str, u32>) = Default::default();
    for i in s.nodes_in(file) {
        let Some(k) = of.get(&i) else { continue };
        let Some((home, _)) = g.at(i as usize).qname().rsplit_once(['.', ':']) else { continue };
        if !homes.contains_key(home) {
            if !types.iter().any(|t| home.trim_end_matches(':').ends_with(t)) { continue; }
            homes.insert(home, all.len() as u32);
            all.push(vec![]);
        }
        at.insert(i, homes[home]);
        all[homes[home] as usize].push(*k);
    }
    (at, all)
}
/// What is called, by the name under which it can be imported.
fn imported(facts: Option<&FileFacts>, callee: &str) -> Option<String> {
    let (i, n) = facts?.imports.iter().flat_map(|i| i.names.iter().map(move |n| (i, n))).filter(|(_, n)| !n.alias.is_empty() && callee.strip_prefix(&n.alias).is_some_and(|r| r.is_empty() || r.starts_with('.'))).max_by_key(|x| x.1.alias.len())?;
    let from = i.specifier.trim_start_matches("node:").replace("::", ".");
    Some(format!("{from}{}{}", if matches!(n.name.as_str(), "*" | "default") { String::new() } else { format!(".{}", n.name) }, &callee[n.alias.len()..]))
}
/// The class that is called where some code ends.
pub fn class_called(s: &Setting, file: u32, end: u32) -> Option<usize> { s.uses_ending(file, end).into_iter().filter(|e| e.kind == EdgeKind::Calls && e.confidence() > Confidence::Heuristic).find_map(|e| s.graph.idx(e.dst()).filter(|t| is_type(&s.graph.at(*t)))) }
/// The fields of the class that is called here, in order, if it only says what
/// they are and nothing about how one is made; and if those are surely all.
fn record<'a>(s: &'a Setting, class: Option<(usize, bool)>) -> Option<(Vec<&'a str>, bool)> {
    let g = &s.graph;
    let (mut at, mut sure) = class?;
    // `kind: str` is a field of every object, `limit = 3` is not.
    let typed = |n: &Node<'_>| s.around.file(n.path()).and_then(|f| s.source(f)).is_some_and(|src| src.get(n.start as usize..n.end as usize).and_then(|t| t.strip_prefix(n.name())).is_some_and(|t| t.trim_start().starts_with(':')));
    let mut out = vec![];
    for _ in 0..s.cx.limit(&BASES) {
        let mut own: Vec<Node<'_>> = g.out(at).filter(|(e, _)| e.kind == EdgeKind::Contains).filter_map(|(e, _)| g.node(e.dst())).filter(|n| matches!(SymbolKind::parse(n.sub()), Some(SymbolKind::Field | SymbolKind::Property)) && typed(n)).collect();
        own.sort_by_key(|n| n.start);
        // Those of the base come first.
        out.splice(0..0, own.iter().map(|n| n.name()));
        let Some(up) = g.out(at).filter(|(e, _)| e.kind == EdgeKind::Extends).find_map(|(e, _)| g.idx(e.dst())) else { break };
        sure &= is_type(&g.at(up));
        at = up;
    }
    (!out.is_empty()).then_some((out, sure))
}
/// Turns models into moves between the places of one file.
struct Said<'a> { flow: &'a FileFlow, back: &'a OnceLock<Back>, /// Is the code at a place the name of something from elsewhere, and of no
    /// function of the project?
    unseen: &'a dyn Fn(u32) -> bool, made: &'a FxHashMap<Span, u32>, moves: FxHashMap<u32, Vec<Move>>, returns: FxHashMap<u32, Vec<(u32, Move)>>, modelled: FxHashSet<u32>, bound: FxHashMap<u32, Bound>, /// By call and what it is given, under which names.
    gone: FxHashMap<(u32, u32), Vec<Vec<u32>>>, same: FxHashMap<u32, u32> }
/// The name that the value at a place says.
fn key_at(f: &FileFlow, src: &str, p: u32) -> u32 { f.key(f.place(p).span.text(src)).unwrap_or(Held::by(p)) }
/// A name of the file, if it has it.
fn named(f: &FileFlow, n: &str) -> u32 { f.names().iter().position(|x| x == n).map_or(ANY, |i| i as u32) }
impl Said<'_> {
    /// `new Map([["a", x], ["b", y]])`: each value goes under its name. Where
    /// the list is not written out, it is not known which name that is.
    fn pairs(&self, src: &str, list: u32, to: u32, sure: bool) -> Vec<(u32, Move)> {
        let (f, back) = (self.flow, self.back.get_or_init(|| self.flow.backward()));
        let (zero, one) = (named(f, "0"), named(f, "1"));
        let all = f.written(back, list).and_then(|v| v.into_iter().map(|(_, pair)| {
            let v = f.written(back, pair)?;
            let at = |n: u32| { let mut of = v.iter().filter(|x| x.0 == n).map(|x| x.1); of.next().filter(|_| of.next().is_none()) };
            Some((key_at(f, src, at(zero)?), at(one)?))
        }).collect::<Option<Vec<_>>>());
        let to = || To::Place(to);
        match all.filter(|v| !v.is_empty()) {
            Some(v) => v.into_iter().map(|(key, value)| (value, Move { to: to(), take: Take::Parts(0, true), put: vec![key], sure })).collect(),
            None => vec![(list, Move { to: to(), take: Take::Pairs(one), put: vec![ANY], sure: false })],
        }
    }
    /// Each argument goes under the name of its field.
    fn fields(&mut self, site: u32, fields: &[&str], sure: bool, args: &[&Argument], known: &mut FxHashSet<(u32, u32)>) {
        let (f, c) = (self.flow, self.flow.calls[site as usize]);
        for a in args.iter().filter(|a| a.place != NONE && a.position != Position::Receiver) {
            let name = match &a.position { Position::At(i) => fields.get(*i as usize).copied(), Position::Named(n) => Some(n.as_str()), _ => None };
            let put = name.and_then(|n| f.names().iter().position(|x| x == n)).map_or(ANY, |i| i as u32);
            known.insert((a.place, c.place));
            self.moves.entry(a.place).or_default().push(Move { to: To::Place(c.place), take: Take::Parts(0, true), put: vec![put], sure: sure && put != ANY });
        }
        self.modelled.insert(site);
    }
    fn of(&mut self, src: &str, site: u32, m: &Model, args: &[&Argument], sure: bool, known: &mut FxHashSet<(u32, u32)>) {
        let (f, c) = (self.flow, self.flow.calls[site as usize]);
        // Which argument is which end; several can be the last one.
        let ends: Vec<(usize, u32)> = args.iter().filter(|a| a.place != NONE).filter_map(|a| Some((match a.position { Position::Receiver => Some(0), Position::At(i) => m.given(i as usize), _ => None }?, a.place))).collect();
        let at = |i: usize| ends.iter().filter(move |e| e.0 == i).map(|e| e.1);
        // `button.bind("click", f)` is something else.
        if m.binds.and_then(|b| at(b.1?).next()).is_some_and(|o| f.key(f.place(o).span.text(src)).is_some()) { return; }
        // A function written right here, or earlier and kept in a variable.
        let here = |p: u32| self.made.get(&f.place(p).span).copied();
        let runs: Vec<(u32, u32)> = ends.iter().filter(|e| m.flows.iter().any(|w| matches!(w.to, End::Enters(i, _) if i == e.0) || matches!(w.from, End::Returns(i) if i == e.0))).filter_map(|e| Some((e.1, here(e.1).or_else(|| {
            match f.sources(self.back.get_or_init(|| f.backward()), e.1, &|p| here(p).is_some())?[..] { [p] => here(p), _ => None }
        })?))).collect();
        let made = |p: u32| runs.iter().find(|r| r.0 == p).map(|r| r.1).or_else(|| here(p));
        known.extend(ends.iter().map(|e| (e.1, c.place)));
        known.extend(f.places_at(c.callee).into_iter().map(|p| (p, c.place)));
        for k in ends.iter().filter_map(|e| made(e.1)) { known.extend(f.functions[k as usize].parameters.iter().map(|p| (c.place, p.place))); }
        self.modelled.insert(site);
        if let Some((function, object)) = m.binds && let Some(function) = at(function).next() {
            let object = object.and_then(|o| at(o).next());
            // Those that are neither come last.
            let before = args.iter().filter(|a| matches!(a.position, Position::At(_)) && (a.place == function || Some(a.place) == object)).count() as u32;
            let given: Vec<(u32, Position)> = args.iter().filter(|a| a.place != NONE).filter_map(|a| Some((a.place, match &a.position { Position::At(i) => Position::At(i.checked_sub(before)?), Position::Named(n) => Position::Named(n.clone()), _ => return None }))).collect();
            let first = given.iter().filter(|g| matches!(g.1, Position::At(_))).count() as u32;
            known.extend(given.iter().map(|g| (g.0, c.place)));
            self.bound.insert(site, Bound { function, object, given, first });
        }
        let key = |i: usize| at(i).next().map_or(ANY, |p| key_at(f, src, p));
        // Another call of that name may do less.
        if sure { for (i, of) in &m.gone { for p in at(*i) { self.gone.entry((site, p)).or_default().push(match of { Of::Key(k) => vec![key(*k)], _ => vec![] }); } } }
        // One that no code here has, as `String` in `xs.map(String)`: what it
        // gets comes out of it, as far as anybody knows.
        let through: Vec<Flow> = m.flows.iter().filter_map(|a| match a.to { End::Enters(i, _) if at(i).any(|p| (self.unseen)(p)) => Some((a, i)), _ => None })
            .flat_map(|(a, i)| m.flows.iter().filter(move |b| b.from == End::Returns(i)).map(|b| Flow { to: b.to.clone(), put: b.put, same: false, ..a.clone() })).collect();
        for (w, sure) in m.flows.iter().map(|w| (w, sure)).chain(through.iter().map(|w| (w, false))) {
            if let Flow { from: End::Given(i), take: Of::Parts(0, _), to: End::Result, put: Of::Parts(0, _), same: true } = w && sure && let Some(p) = at(*i).next() { self.same.insert(c.place, p); }
            if w.take == Of::Pairs && let End::Given(i) = w.from {
                for p in at(i) { for (from, m) in self.pairs(src, p, c.place, sure) { self.moves.entry(from).or_default().push(m); } }
                continue;
            }
            let put = match w.put { Of::Number => vec![ANY], Of::Key(k) => vec![key(k)], Of::Parts(n, _) => vec![ANY; n as usize], Of::At(n, i) => { let mut v = vec![ANY; n as usize - 1]; v.push(named(f, &i.to_string())); v } Of::Everything | Of::Pairs => unreachable!("refused when read") };
            let take = match w.take { Of::Key(k) => Take::Named(key(k)), Of::Parts(n, all) => Take::Parts(n, all), Of::Everything => Take::Everything, Of::Number => Take::Items, Of::At(..) | Of::Pairs => unreachable!("told above") };
            // Where it goes, and the names under which it is there.
            let mut to: Vec<(To, Vec<u32>)> = vec![];
            match w.to {
                End::Result => to.push((To::Place(c.place), put)),
                End::Given(i) => for p in at(i) { to.extend(f.touches.iter().filter(|t| t.call == c.place && t.given == p && t.exact && t.inside.is_empty()).map(|t| (To::Place(t.to), t.path.iter().chain(&put).copied().collect()))); },
                End::Enters(i, nth) => for p in at(i) { match made(p) {
                    Some(k) => to.extend(f.functions[k as usize].parameters.iter().filter(|p| p.place != NONE && p.position == Position::At(nth - 1) ).map(|p| (To::Place(p.place), put.clone()))),
                    None => to.push((To::Enters { site, given: p, nth }, put.clone())),
                } },
                End::Returns(_) => unreachable!("refused when read"),
            }
            for (to, put) in to {
                if w.put == Of::Number && let (To::Place(to), End::Given(i)) = (&to, &w.from) {
                    // Those before `$$$X` count too.
                    for (n, p) in at(*i).enumerate() { self.moves.entry(p).or_default().push(Move { to: To::Place(*to), take, put: vec![f.names().iter().position(|x| *x == n.to_string()).map_or(ANY, |i| i as u32)], sure }); }
                    continue;
                }
                let one = |sure: bool| Move { to: match to { To::Place(p) => To::Place(p), To::Enters { site, given, nth } => To::Enters { site, given, nth } }, take, put: put.clone(), sure };
                match w.from {
                    // What a function it is given does is told by `$F()`.
                    End::Given(i) => for p in at(i).filter(|p| made(*p).is_none()) { self.moves.entry(p).or_default().push(one(sure)); },
                    End::Returns(i) => for p in at(i) { match made(p) {
                        Some(k) => for (r, s) in &f.functions[k as usize].results { self.moves.entry(*r).or_default().push(one(sure && *s)); },
                        None => self.returns.entry(site).or_default().push((p, one(sure))),
                    } },
                    End::Result | End::Enters(..) => unreachable!("refused when read"),
                }
            }
        }
    }
}
/// Some code on one line, as a step of a path.
pub fn label(path: &str, f: &File, s: Span) -> String { shorten(path, &f.src, s, f.line(s.start)) }
