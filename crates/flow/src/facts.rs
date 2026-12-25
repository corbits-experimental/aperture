//! What must hold for a node to run, as far as it can be told from the text:
//! below `if (mode === "a")` that `mode` is `"a"`. No value goes from there to
//! a node for which `mode` must be `"b"`, and none comes there from a call
//! that gives `"b"`.
//!
//! Only names that keep their value while the function runs count, and what is
//! under a name in them (`user.admin`) if nothing touches the object. The
//! questions are: is it a constant or one of several, and does it count as
//! true. Other tests, as that a pattern matches, only make it less certain that
//! the value gets past them. Of each function at most 64 facts are kept, one bit each; those that
//! nothing could go against are left out.

use crate::order::Graph;
use crate::build::Edge;
use crate::values::{HIDDEN, Values};
use crate::{NONE, Parameter};
use rustc_hash::FxHashMap;

/// A value that is written out. Two of a different sort may still be equal
/// (`1 == true`), so only those of one sort are told apart, and none from all.
#[derive(Clone, Debug, PartialEq)]
pub enum Const { Text(String), Number(f64), Bool(bool), None, /// `Role.Admin`: the type and the name in it.
    Name(String, String) }
impl Const {
    pub fn read(code: &str) -> Option<Const> {
        let mut t = code.trim();
        while let Some(r) = t.strip_prefix('&').or_else(|| t.strip_prefix('(').and_then(|r| r.strip_suffix(')'))) { t = r.trim(); }
        Some(match t {
            "true" | "True" => Const::Bool(true),
            "false" | "False" => Const::Bool(false),
            "null" | "None" | "nil" | "undefined" => Const::None,
            _ if t.starts_with(['"', '\'', '`']) => {
                let q = t.chars().next()?;
                let inner = t.strip_prefix(q)?.strip_suffix(q)?;
                // `"a" + "b"` also starts and ends so; an escape has many forms.
                if inner.contains([q, '\\']) || q == '`' && inner.contains("${") { return None; }
                Const::Text(inner.into())
            }
            _ if t.starts_with(|c: char| c.is_ascii_digit() || c == '-') => Const::Number(t.parse().ok()?),
            _ => {
                let (of, name) = t.rsplit_once("::").or_else(|| t.rsplit_once('.'))?;
                let last = of.rsplit(['.', ':']).next()?;
                let word = |s: &str| s.starts_with(|c: char| c.is_ascii_uppercase()) && s.chars().all(|c| c.is_alphanumeric() || c == '_');
                if !word(last) || !word(name) || !of.chars().all(|c| c.is_alphanumeric() || "_.:".contains(c)) { return None; }
                Const::Name(of.into(), name.into())
            }
        })
    }
    /// Surely another value?
    fn differs(&self, o: &Const) -> bool {
        match (self, o) {
            (Const::Name(a, x), Const::Name(b, y)) => a == b && x != y,
            (Const::Text(_), Const::Text(_)) | (Const::Number(_), Const::Number(_)) | (Const::Bool(_), Const::Bool(_)) => self != o,
            (Const::None, Const::Name(..)) | (Const::Name(..), Const::None) => false,
            (Const::None, x) | (x, Const::None) => *x != Const::None,
            _ => false,
        }
    }
    fn counts(&self) -> Option<bool> {
        match self { Const::Text(t) => Some(!t.is_empty()), Const::Number(n) => Some(*n != 0.0), Const::Bool(b) => Some(*b), Const::None => Some(false), Const::Name(..) => None }
    }
}
/// That a name is a constant, or counts as true; or that this is not so.
#[derive(Clone, Debug, PartialEq)]
pub struct Fact { /// If the name is a parameter, which one of the function's.
    pub parameter: Option<u32>, /// The names that lead to it in there.
    pub path: Vec<u32>, /// It is one of these, or if there are none it counts as true.
    pub is: Vec<Const>, pub holds: bool }
impl Fact {
    /// Can this not hold if the name has this value?
    pub fn excludes(&self, c: &Const) -> bool {
        if self.is.is_empty() { c.counts() == Some(!self.holds) } else if self.holds { self.is.iter().all(|d| c.differs(d)) } else { self.is.contains(c) }
    }
    /// Can the two not hold for the same value?
    fn against(&self, o: &Fact) -> bool {
        let known = |f: &Fact| f.holds && !f.is.is_empty();
        if known(self) && self.is.iter().all(|c| o.excludes(c)) || known(o) && o.is.iter().all(|c| self.excludes(c)) { return true; }
        self.is == o.is && self.holds != o.holds
    }
}
/// A fact as it is found, about a variable.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Asked { pub var: u32, pub path: Vec<u32>, pub is: Vec<Const>, pub holds: bool, /// Some other test of the value.
    pub other: bool }
/// Facts that hold at a node, and all that cannot hold there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Holds { pub these: u64, pub not: u64 }

/// How a variable gets its values.
pub(crate) struct Variable<'a> { pub owner: u32, pub pointed: bool, pub sets: &'a [(u32, u32, bool)] }

/// What is found out about a function.
#[derive(Default)]
pub(crate) struct Found { pub facts: Vec<Fact>, pub at: Vec<(u32, Holds)>, /// Nodes that run only if a variable has passed a test.
    pub tested: Vec<(u32, u32)> }
/// The facts of one function that matter, and what holds at its nodes.
/// `asked` is numbered from 1, as in the edges.
pub(crate) fn find<'a>(function: u32, n: usize, edges: &[Edge], asked: &[Asked], parameters: &[Parameter], loops: &[(u32, bool)], v: &Values, known: &dyn Fn(u32) -> Variable<'a>) -> Found {
    if asked.is_empty() { return Default::default(); }
    let tree = Above::new(n, edges);
    let node = |p: u32| v.places[p as usize].node;
    // Where the variable of a question has the value that it keeps.
    let steady = |a: &Asked| -> Option<u32> {
        let k = known(a.var);
        if k.owner != function || k.pointed { return None; }
        let (inside, whole): (Vec<u32>, Vec<u32>) = k.sets.iter().map(|s| s.1).partition(|p| v.places[*p as usize].span == HIDDEN);
        // What is in a list decides if it counts as true.
        if (a.is.is_empty() || !a.path.is_empty()) && !inside.is_empty() { return None; }
        let first = *whole.first()?;
        // A parameter gets the value for when none is given in the same place.
        if whole.iter().any(|p| v.places[*p as usize].span != v.places[first as usize].span || node(*p) != NONE && loops[node(*p) as usize].1) { return None; }
        Some(first)
    };
    // Written out or not, a value that had to pass a test may not get there.
    let passes = |a: &Asked| a.holds && a.path.is_empty() && (a.other || !a.is.is_empty());
    let mut tested: Vec<(u32, u32)> = vec![];
    if asked.iter().any(passes) {
        let mut under: Vec<Vec<u32>> = vec![vec![]; tree.up.len()];
        for x in &tree.order {
            if *x == 0 { continue; }
            let mut v = under[tree.up[*x as usize] as usize].clone();
            if let Some(a) = tree.fact.get((*x as usize).wrapping_sub(n)).map(|f| &asked[*f as usize - 1]).filter(|a| passes(a)) && !v.contains(&a.var) { v.push(a.var); }
            if (*x as usize) < n { tested.extend(v.iter().map(|w| (*x, *w))); }
            under[*x as usize] = v;
        }
    }
    let found: Vec<(usize, Fact, u32)> = asked.iter().enumerate().filter(|(_, a)| !a.other).filter_map(|(i, a)| {
        let p = steady(a)?;
        let from = edges.iter().find(|e| e.fact as usize == i + 1)?.from;
        if node(p) != NONE && !tree.is_above(node(p), from) { return None; }
        let parameter = parameters.iter().position(|q| q.place != NONE && v.places[q.place as usize].span == v.places[p as usize].span).map(|i| i as u32);
        Some((i, Fact { parameter, path: a.path.clone(), is: a.is.clone(), holds: a.holds }, a.var))
    }).collect();
    // The same question can be asked in several places.
    let mut facts: Vec<(Fact, u32)> = vec![];
    let mut bit = vec![u64::BITS; asked.len() + 1];
    for (i, f, var) in &found {
        if f.parameter.is_none() && !found.iter().any(|(_, g, w)| w == var && g.path == f.path && f.against(g)) { continue; }
        let at = facts.iter().position(|(g, w)| w == var && g == f).unwrap_or_else(|| { facts.push((f.clone(), *var)); facts.len() - 1 });
        if at < u64::BITS as usize { bit[i + 1] = at as u32; }
    }
    facts.truncate(u64::BITS as usize);
    if facts.is_empty() { return Found { tested, ..Default::default() }; }
    let not: Vec<u64> = facts.iter().map(|(f, a)| facts.iter().enumerate().filter(|(_, (g, b))| a == b && f.path == g.path && f.against(g)).map(|(j, _)| 1 << j).sum()).collect();
    let mut out: Vec<(u32, Holds)> = vec![];
    let mut at: Vec<Holds> = vec![Holds::default(); tree.up.len()];
    for x in &tree.order {
        let mut h = if *x == 0 { Holds::default() } else { at[tree.up[*x as usize] as usize] };
        let fact = tree.fact.get((*x as usize).wrapping_sub(n)).map_or(u64::BITS, |f| bit[*f as usize]);
        if fact < u64::BITS { h.these |= 1 << fact; h.not |= not[fact as usize]; }
        at[*x as usize] = h;
        if (*x as usize) < n && h.these != 0 { out.push((*x, h)); }
    }
    Found { facts: facts.into_iter().map(|f| f.0).collect(), at: out, tested }
}

/// For each node the last one that every way to it comes by. The edges of a
/// test on which one fact holds are a node of their own, after all others.
struct Above { up: Vec<u32>, order: Vec<u32>, rank: Vec<u32>, fact: Vec<u32> }
impl Above {
    fn new(n: usize, edges: &[Edge]) -> Above {
        let (mut fact, mut own, mut all): (Vec<u32>, FxHashMap<(u32, u32), u32>, Vec<(u32, u32)>) = Default::default();
        for e in edges {
            if e.fact == 0 { all.push((e.from, e.to)); continue; }
            let x = *own.entry((e.from, e.fact)).or_insert_with(|| { fact.push(e.fact); all.push((e.from, (n + fact.len() - 1) as u32)); (n + fact.len() - 1) as u32 });
            all.push((x, e.to));
        }
        let size = n + fact.len();
        let g = Graph::new(size, &all);
        let mut before: Vec<Vec<u32>> = vec![vec![]; size];
        for (a, b) in &all { before[*b as usize].push(*a); }
        // Each node after the ones that lead to it, loops aside.
        let (mut order, mut seen, mut work) = (vec![], vec![false; size], vec![(0u32, 0usize)]);
        seen[0] = true;
        while let Some((x, i)) = work.pop() {
            match g.after(x).get(i) {
                Some(y) => { work.push((x, i + 1)); if !std::mem::replace(&mut seen[*y as usize], true) { work.push((*y, 0)); } }
                None => order.push(x),
            }
        }
        order.reverse();
        let mut rank = vec![NONE; size];
        for (i, x) in order.iter().enumerate() { rank[*x as usize] = i as u32; }
        let mut up = vec![NONE; size];
        up[0] = 0;
        loop {
            let mut same = true;
            for x in &order[1..] {
                let mut to = NONE;
                for b in &before[*x as usize] {
                    if up[*b as usize] == NONE { continue; }
                    let (mut a, mut b) = (*b, if to == NONE { *b } else { to });
                    while a != b { if rank[a as usize] > rank[b as usize] { a = up[a as usize]; } else { b = up[b as usize]; } }
                    to = a;
                }
                if up[*x as usize] != to { up[*x as usize] = to; same = false; }
            }
            if same { break; }
        }
        Above { up, order, rank, fact }
    }
    fn is_above(&self, a: u32, mut b: u32) -> bool {
        if self.rank[a as usize] == NONE || self.rank[b as usize] == NONE { return false; }
        while self.rank[b as usize] > self.rank[a as usize] { b = self.up[b as usize]; }
        a == b
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fact(is: Option<&str>, holds: bool) -> Fact { Fact { parameter: None, path: vec![], is: is.into_iter().flat_map(|c| c.split('|')).map(|c| Const::read(c).unwrap()).collect(), holds } }
    #[test]
    fn constants() {
        for (a, b, differ) in [("'a'", "\"a\"", false), ("'a'", "'b'", true), ("1", "2", true), ("1", "1.0", false), ("1", "true", false), ("None", "''", true), ("null", "undefined", false), ("Role::A", "&Role::B", true), ("Role.A", "Other.B", false), ("null", "Role.A", false)] {
            assert_eq!(Const::read(a).unwrap().differs(&Const::read(b).unwrap()), differ, "{a} {b}");
        }
        for t in ["\"a\" + \"b\"", "`${x}`", "role", "role.name", "f(1)", "\"\\n\"", "1 + 2", "Some(x)", "a.B"] { assert_eq!(Const::read(t), None, "{t}"); }
    }
    #[test]
    fn against() {
        for (a, b, not) in [
            (fact(None, true), fact(None, false), true), (fact(None, true), fact(None, true), false),
            (fact(Some("'a'"), true), fact(Some("'b'"), true), true), (fact(Some("'a'"), false), fact(Some("'b'"), false), false),
            (fact(Some("'a'"), true), fact(Some("'a'"), false), true), (fact(Some("'a'"), true), fact(Some("'b'"), false), false),
            (fact(Some("'a'|'b'"), true), fact(Some("'c'"), true), true), (fact(Some("'a'|'b'"), true), fact(Some("'b'"), true), false),
            (fact(Some("'a'|'b'"), false), fact(Some("'a'"), true), true), (fact(Some("'a'"), false), fact(Some("'a'|'b'"), true), false), (fact(Some("'a'|'b'"), true), fact(Some("'a'|'b'"), false), true),
            (fact(Some("null"), true), fact(None, true), true), (fact(Some("'a'"), true), fact(None, false), true), (fact(Some("null"), false), fact(None, false), false),
        ] { assert_eq!((a.against(&b), b.against(&a)), (not, not), "{a:?} {b:?}"); }
    }
}
