//! What can run after what, inside one function.

use crate::files::{File, Files, label};
use aperture_analysis_flow::NodeKind;
use aperture_query::plan::{Set, Test};
use aperture_query::relation::{Database, Val};
use aperture_query::vocabulary::{About, Asked, Facts, Setting, Supplier};
use aperture_query::words::*;
use std::rc::Rc;

pub struct Execution;
const STEPS: Steps = Steps { enter: "runs from", stands: "runs at", takes: "runs into", covers: "runs into", loose: "runs anyhow", enter_loose: "runs from anyhow", guess: None };
impl Supplier for Execution {
    fn words(&self) -> Words {
        let kind = |word: &'static str| Kind { word, gives: word, set: Set::from("doors", vec![(0, Test::Is(Val::text(word)))], 1) };
        Words { kinds: vec![kind("entry"), kind("exit")], along: vec![Along { word: "execution", of: &["code", "part", "call", "loop", "branch", "try", "entry", "exit"], rel: "runs", rests: false, steps: Some(STEPS) }], ..Default::default() }
    }
    fn relations<'a>(&self, s: &'a Setting<'a>, db: &mut Database<'a>) {
        let w = Rc::new(Order { s, files: Files::new(s) });
        let ids = |v: Vec<(u32, bool)>| -> Facts { v.into_iter().map(|(i, sure)| (vec![Val::Id(i)], sure)).collect() };
        let d = w.clone();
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
fn sure(v: Vec<(u32, bool)>) -> Vec<(u32, bool)> { v.into_iter().map(|x| (x.0, true)).collect() }
struct Order<'a> { s: &'a Setting<'a>, files: Files }
impl Order<'_> {
    fn doors(&self, which: &str) -> Vec<u32> {
        let all = self.files.every(self.s);
        let sort = if which == "entry" { "entry" } else { "exit" };
        all.iter().flat_map(|(file, f)| {
            let path = &self.s.graph.at(*file as usize).path();
            f.flow.functions.iter().enumerate().map(|(k, x)| {
                let name = match f.node[k].and_then(|n| self.s.node(n)) { Some(n) => n.qname().to_string(), None if k == 0 => path.to_string(), None => "a function".into() };
                self.s.make(sort, &format!("{file}:{k}"), &format!("{sort} of {name}{}", if k == 0 { String::new() } else { format!(" ({path}:{})", f.line(x.span.start)) }), None)
            }).collect::<Vec<_>>()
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
