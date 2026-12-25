//! What can run after what, inside one function.

use crate::files::{File, Files, label};
use aperture_flow::NodeKind;
use aperture_query::plan::{Set, Test};
use aperture_model::{Error, Result, Span};
use aperture_query::relation::{Database, Relation, Take, Val};
use aperture_query::vocabulary::{About, Asked, Facts, Setting, Supplier};
use aperture_query::words::*;
use std::rc::Rc;

pub struct Execution;
const STEPS: Steps = Steps { enter: "runs from", stands: "runs at", takes: "runs into", covers: "runs into", loose: "runs anyhow", enter_loose: "runs from anyhow", guess: None, near: Some(Near { any: "beside", all: &[("entry", "entry beside"), ("exit", "exit beside")] }) };
impl Supplier for Execution {
    fn words(&self) -> Words {
        let kind = |word: &'static str| Kind { word, gives: word, set: Set::from("doors", vec![(0, Test::Is(Val::text(word)))], 1) };
        Words { kinds: vec![kind("entry"), kind("exit")], along: vec![Along { word: "execution", of: &["code", "part", "call", "loop", "branch", "try", "entry", "exit"], rel: "runs", rests: false, steps: Some(STEPS) }], ..Default::default() }
    }
    fn relations<'a>(&self, s: &'a Setting<'a>, db: &mut Database<'a>) {
        let w = Rc::new(Order { s, files: Files::new(s) });
        let ids = |v: Vec<(u32, bool)>| -> Facts { v.into_iter().map(|(i, sure)| (vec![Val::Id(i)], sure)).collect() };
        let d = w.clone();
        db.add(Beside(w.clone()));
        for (name, sort) in [("entry beside", "entry"), ("exit beside", "exit")] { let w = w.clone(); db.add(About::links(name, &["thing", "door"], move |i| w.doors_in(i, sort).into_iter().map(|d| (d, true)).collect())); }
        db.add(Asked::new("doors", &["which", "door"], move |k| Ok(d.doors(k).into_iter().map(|i| (vec![Val::Id(i)], true)).collect())));
        macro_rules! add { ($name:expr, $of:expr, |$i:ident, $w:ident| $e:expr) => {{ let $w = w.clone(); db.add(About::new($name, &[$of, "to"], move |$i| Ok(ids($e)))); }}; }
        add!("runs from", "thing", |i, w| w.enter(i));
        add!("runs from anyhow", "thing", |i, w| sure(w.enter(i)));
        add!("runs", "step", |i, w| w.next(i));
        add!("runs anyhow", "step", |i, w| sure(w.next(i)));
        add!("runs at", "step", |i, w| w.stands(i));
        add!("runs into", "thing", |i, w| w.takes(i));
    }
}
/// What stands in the same file, and so in no other function than those that a
/// path from here can be in. Asked from either side.
struct Beside<'a>(Rc<Order<'a>>);
impl Relation for Beside<'_> {
    fn name(&self) -> &str { "beside" }
    fn columns(&self) -> &[&'static str] { &["thing", "to"] }
    fn cost(&self, known: &[bool]) -> Option<f64> { known.iter().any(|k| *k).then_some(20.0) }
    fn rows(&self, known: &[Option<Val>], _: &[bool], take: Take) -> Result<()> {
        let (Some(Val::Id(i)), turned) = (if known[0].is_some() { (&known[0], false) } else { (&known[1], true) }) else { return Err(Error::invalid("`beside` needs a thing")) };
        let s = self.0.s;
        let Some((file, _)) = s.at(*i) else { return Err(Error::invalid("`beside` is of code")) };
        for j in s.made_in(file).into_iter().map(|x| x.0) {
            let r = if turned { [Val::Id(j), Val::Id(*i)] } else { [Val::Id(*i), Val::Id(j)] };
            if known.iter().zip(&r).all(|(k, v)| k.as_ref().is_none_or(|k| k == v)) { take(&r, true); }
        }
        Ok(())
    }
}
fn sure(v: Vec<(u32, bool)>) -> Vec<(u32, bool)> { v.into_iter().map(|x| (x.0, true)).collect() }
struct Order<'a> { s: &'a Setting<'a>, files: Files }
impl Order<'_> {
    fn doors(&self, which: &str) -> Vec<u32> {
        let sort = if which == "entry" { "entry" } else { "exit" };
        self.files.every(self.s).iter().flat_map(|(file, f)| self.doors_of(*file, f, sort, Span { start: 0, end: u32::MAX })).collect()
    }
    /// Those of the functions that it is in, or that are in it.
    fn doors_in(&self, i: u32, sort: &'static str) -> Vec<u32> { self.s.at(i).and_then(|(file, span)| Some(self.doors_of(file, &*self.files.get(self.s, file)?, sort, span))).unwrap_or_default() }
    fn doors_of(&self, file: u32, f: &File, sort: &'static str, at: Span) -> Vec<u32> {
        let path = &self.s.graph.at(file as usize).path();
        f.flow.functions.iter().enumerate().filter(|(k, x)| *k == 0 || x.span.start <= at.end && at.start <= x.span.end).map(|(k, x)| {
            let name = match f.node[k].and_then(|n| self.s.node(n)) { Some(n) => n.qname().to_string(), None if k == 0 => path.to_string(), None => "a function".into() };
            self.s.make(sort, &format!("{file}:{k}"), &format!("{sort} of {name}{}", if k == 0 { String::new() } else { format!(" ({path}:{})", f.line(x.span.start)) }), None)
        }).collect()
    }
    /// `not` has the facts of the function that cannot hold on the way here:
    /// a path does not take both sides of `if (a)`.
    fn step(&self, file: u32, f: &File, n: u32, not: u64) -> u32 {
        let x = f.flow.nodes[n as usize];
        let path = &self.s.graph.at(file as usize).path();
        let end = |what: &str| format!("{what} ({path}:{})", f.line(f.flow.functions[x.function as usize].span.start));
        let name = match x.kind { NodeKind::Entry => end("entry"), NodeKind::Exit => end("exit"), NodeKind::Failed => end("an error"), _ => label(path, f, x.span) };
        let key = if not == 0 { format!("{file}:{n}") } else { format!("{file}:{n}:{not}") };
        self.s.make("execution step", &key, &name, None)
    }
    fn read(&self, i: u32, sort: &str) -> Option<(u32, u32)> { let m = self.s.made(i).filter(|m| m.sort == sort)?; let (a, b) = m.key.split_once(':')?; Some((a.parse().ok()?, b.parse().ok()?)) }
    /// The nodes of a thing. What is before the entry or after the exit of a
    /// function is not known here.
    fn nodes(&self, i: u32, from: bool) -> Vec<(u32, bool)> {
        for (sort, door) in [("entry", 0), ("exit", 1)] {
            if let Some((file, k)) = self.read(i, sort) { let Some(f) = self.files.get(self.s, file) else { return vec![] }; let x = &f.flow.functions[k as usize]; return vec![(self.step(file, &f, if door == 0 { x.entry() } else { x.exit() }, 0), true)]; }
        }
        let Some((file, span)) = self.s.at(i) else { return vec![] };
        let Some(f) = self.files.get(self.s, file) else { return vec![] };
        let v = if from { f.flow.begin(span) } else { f.flow.nodes_at(span).into_iter().map(|n| (n, true)).collect() };
        v.into_iter().map(|(n, sure)| (self.step(file, &f, n, 0), sure)).collect()
    }
    fn enter(&self, i: u32) -> Vec<(u32, bool)> { self.nodes(i, true) }
    fn takes(&self, i: u32) -> Vec<(u32, bool)> { self.nodes(i, false) }
    fn next(&self, i: u32) -> Vec<(u32, bool)> {
        let Some((file, n, not)) = self.at(i) else { return vec![] };
        let Some(f) = self.files.get(self.s, file) else { return vec![] };
        let Some(not) = f.flow.runs_with(n, not) else { return vec![] };
        f.flow.after(n).iter().filter_map(|e| Some((self.step(file, &f, e.to, f.flow.runs_with(e.to, not)?), e.certain))).collect()
    }
    /// The file, the node, and the facts that cannot hold.
    fn at(&self, i: u32) -> Option<(u32, u32, u64)> {
        let m = self.s.made(i).filter(|m| m.sort == "execution step")?;
        let mut k = m.key.split(':');
        Some((k.next()?.parse().ok()?, k.next()?.parse().ok()?, k.next().map_or(Some(0), |n| n.parse().ok())?))
    }
    /// Where a path ends is a node, however it got there.
    fn stands(&self, i: u32) -> Vec<(u32, bool)> {
        let Some((file, n, _)) = self.at(i) else { return vec![] };
        self.files.get(self.s, file).map(|f| (self.step(file, &f, n, 0), true)).into_iter().collect()
    }
}
