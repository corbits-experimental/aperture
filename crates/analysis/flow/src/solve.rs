//! Which value of a variable does each use see? Joints are made only where
//! ways meet and only for variables that someone reads there, so the graph
//! stays about as large as the code (static single assignment, on demand).

use crate::NONE;
use crate::build::{Edge, Read, Set};
use crate::values::{HIDDEN, How, Link, Values};
use rustc_hash::FxHashMap;

/// One read, its links, and the function it is in.
pub(crate) struct Use { pub var: u32, pub function: u32, pub to: u32, pub first: u32, pub end: u32 }

pub(crate) struct Solver<'a> {
    function: u32,
    sets: &'a [Vec<Set>],
    first: Vec<u32>,
    into: Vec<Edge>,
    known: FxHashMap<(u32, u32), u32>,
    work: Vec<(u32, u32, u32)>,
    /// Gives the value a variable has when the function starts, or `NONE`.
    start: &'a mut dyn FnMut(u32, &mut Values) -> u32,
}
impl<'a> Solver<'a> {
    pub fn new(function: u32, sets: &'a [Vec<Set>], edges: &[Edge], start: &'a mut dyn FnMut(u32, &mut Values) -> u32) -> Self {
        let mut into = edges.to_vec();
        into.sort_unstable_by_key(|e| (e.to, e.from));
        let mut first = vec![0u32; sets.len() + 1];
        for e in &into { first[e.to as usize + 1] += 1; }
        for i in 0..sets.len() { first[i + 1] += first[i]; }
        Solver { function, sets, first, into, known: Default::default(), work: vec![], start }
    }
    fn set(&self, node: u32, var: u32, before: usize) -> Option<u32> { self.sets[node as usize][..before].iter().rev().find(|s| s.var == var).map(|s| s.place) }
    fn after(&mut self, node: u32, var: u32, v: &mut Values) -> u32 {
        match self.set(node, var, self.sets[node as usize].len()) { Some(p) => p, None => self.before(node, var, v) }
    }
    /// The value that reaches the start of a node.
    fn before(&mut self, node: u32, var: u32, v: &mut Values) -> u32 {
        let (mut at, mut steps) = (node, 0);
        let found = loop {
            if let Some(p) = self.known.get(&(at, var)) { break *p; }
            // A loop that nothing leads to goes round for ever.
            steps += 1;
            if steps > self.sets.len() { break NONE; }
            let into = &self.into[self.first[at as usize] as usize..self.first[at as usize + 1] as usize];
            match into {
                [] => break if at == 0 { (self.start)(var, v) } else { NONE },
                [e] if e.certain && !e.early => {
                    if let Some(p) = self.set(e.from, var, self.sets[e.from as usize].len()) { break p; }
                    at = e.from;
                }
                _ => {
                    let j = v.add(HIDDEN, at, self.function);
                    self.known.insert((at, var), j);
                    self.work.push((at, var, j));
                    break j;
                }
            }
        };
        self.known.insert((node, var), found);
        found
    }
    pub fn read(&mut self, r: &Read, v: &mut Values) {
        let p = match self.set(r.node, r.var, r.before as usize) { Some(p) => p, None => self.before(r.node, r.var, v) };
        if p != NONE { v.links.push(Link { from: p, to: r.to, path: r.path, how: r.how, certain: true }); }
        while let Some((node, var, j)) = self.work.pop() {
            for i in self.first[node as usize]..self.first[node as usize + 1] {
                let e = self.into[i as usize];
                let p = self.after(e.from, var, v);
                if p != NONE { v.links.push(Link { from: p, to: j, path: 0, how: How::Same, certain: e.certain }); }
                // The error may have come before the node changed anything.
                if e.early {
                    let p = self.before(e.from, var, v);
                    if p != NONE { v.links.push(Link { from: p, to: j, path: 0, how: How::Same, certain: false }); }
                }
            }
        }
    }
}
