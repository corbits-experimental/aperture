//! Dynamic dispatch, resolved by class hierarchy analysis: which methods can
//! run where a method of a supertype is called. Subtypes are nominal
//! (`extends`, `implements`, `impl … for`, embedding) or, where a language
//! allows it, structural: a type or an object that has every method of an
//! interface. The result over-approximates, so whoever shows such a link
//! calls it possible, not certain.

use crate::*;
use rustc_hash::{FxHashMap, FxHashSet};

/// Pairs in order, looked up by the first.
#[derive(Default)]
struct Pairs(Vec<(u32, u32)>);
impl Pairs {
    fn new(mut v: Vec<(u32, u32)>) -> Pairs { v.sort_unstable(); v.dedup(); v.shrink_to_fit(); Pairs(v) }
    fn of(&self, i: u32) -> impl ExactSizeIterator<Item = u32> + '_ {
        let from = self.0.partition_point(|x| x.0 < i);
        self.0[from..from + self.0[from..].partition_point(|x| x.0 == i)].iter().map(|x| x.1)
    }
}

#[derive(Default)]
pub struct Dispatch { below: Pairs, above: Pairs, holds: Pairs, held: Pairs }

fn kind(g: &CodeGraph, i: usize) -> SymbolKind { SymbolKind::parse(g.at(i).sub()).unwrap_or(SymbolKind::Other) }
fn contract(k: SymbolKind) -> bool { matches!(k, SymbolKind::Interface | SymbolKind::Trait) }
/// How many parameters a signature lists after the name, if it has a list.
fn arity(signature: &str, name: &str) -> Option<usize> {
    let rest = &signature[signature.find(name)? + name.len()..];
    let list = &rest[rest.find('(')?..];
    let (mut deep, mut commas, mut any, mut before) = (0i32, 0, false, ' ');
    for c in list.chars() {
        match c {
            '(' | '[' | '{' | '<' => deep += 1,
            '>' if matches!(before, '=' | '-') => {}
            ')' | ']' | '}' | '>' => { deep -= 1; if deep == 0 { return Some(if any { commas + 1 - (before == ',') as usize } else { 0 }); } }
            ',' if deep == 1 => commas += 1,
            c if deep >= 1 && !c.is_whitespace() => any = true,
            _ => {}
        }
        if !c.is_whitespace() { before = c; }
    }
    None
}

struct Types<'g> { g: &'g CodeGraph, /// Members by type, those in other files too.
    own: FxHashMap<usize, Vec<usize>>, ups: FxHashMap<usize, Vec<usize>> }
impl Types<'_> {
    /// Its members and those it inherits, without what it replaces.
    fn all(&self, t: usize) -> Vec<usize> {
        let (mut out, mut names, mut seen, mut at) = (vec![], FxHashSet::default(), FxHashSet::from_iter([t]), vec![t]);
        while !at.is_empty() {
            let mut next = vec![];
            for t in at {
                for m in self.own.get(&t).into_iter().flatten() { if names.insert(self.g.at(*m).name()) { out.push(*m); } }
                for u in self.ups.get(&t).into_iter().flatten() { if seen.insert(*u) { next.push(*u); } }
            }
            at = next;
        }
        out
    }
}

impl Dispatch {
    /// What can run where this method is called, besides itself.
    pub fn below(&self, method: usize) -> impl ExactSizeIterator<Item = usize> + '_ { self.below.of(method as u32).map(|i| i as usize) }
    /// The methods in whose place this one can run.
    pub fn above(&self, method: usize) -> impl ExactSizeIterator<Item = usize> + '_ { self.above.of(method as u32).map(|i| i as usize) }
    /// Every method that others can run in place of.
    pub fn tops(&self) -> impl Iterator<Item = usize> + '_ { self.below.0.chunk_by(|a, b| a.0 == b.0).map(|c| c[0].0 as usize) }
    /// Every function in the value of a definition, and that definition.
    pub fn values(&self) -> impl Iterator<Item = (usize, usize)> + '_ { self.held.0.iter().map(|x| (x.0 as usize, x.1 as usize)) }
    /// The definition whose value has this function in it, as in
    /// `const table = { a() {} }`: it goes wherever that value goes.
    pub fn holder(&self, function: usize) -> Option<usize> { self.held.of(function as u32).next().map(|i| i as usize) }
    /// The functions in the value of this definition.
    pub fn holds(&self, i: usize) -> impl ExactSizeIterator<Item = usize> + '_ { self.holds.of(i as u32).map(|i| i as usize) }

    pub fn new(g: &CodeGraph) -> Dispatch {
        let folder = |i: usize| g.at(i).path().rsplit_once('/').map_or("", |p| p.0);
        let inside = |i: usize| g.out(i).filter(|(e, _)| e.kind == EdgeKind::Contains).map(|x| x.1);
        let member = |m: &usize| { let k = kind(g, *m); k.is_callable() && k != SymbolKind::Constructor || matches!(k, SymbolKind::Property | SymbolKind::Field) };
        let types: Vec<usize> = g.symbols().filter(|(_, n)| SymbolKind::parse(n.sub()).is_some_and(|k| k.is_type())).map(|(i, _)| i).collect();
        let mut t = Types { g, own: types.iter().map(|t| (*t, inside(*t).filter(member).collect())).collect(), ups: Default::default() };
        let by_name: FxHashMap<(&str, &str), usize> = types.iter().map(|t| ((folder(*t), g.at(*t).name()), *t)).collect();
        // Implementation blocks by file, to find the one a link stands in.
        let mut blocks: FxHashMap<&str, Vec<(u32, u32, usize)>> = FxHashMap::default();
        let mut held = vec![];
        for (m, n) in g.symbols() {
            match SymbolKind::parse(n.sub()) {
                Some(SymbolKind::Impl) => blocks.entry(n.path()).or_default().push((n.start, n.end, m)),
                Some(SymbolKind::Method) => {
                    // A method can be in another file than its type.
                    if let Some((of, _)) = n.qname().rsplit_once('.') && let Some(v) = by_name.get(&(folder(m), of)).and_then(|x| t.own.get_mut(x)) && !v.contains(&m) { v.push(m); }
                    let owner = g.inc(m).find(|(e, _)| e.kind == EdgeKind::Contains).map(|x| x.1).filter(|o| g.at(*o).kind == NodeKind::Symbol);
                    if let Some(o) = owner && !kind(g, o).is_type() && kind(g, o) != SymbolKind::Impl && !by_name.contains_key(&(folder(m), g.at(o).qname())) { held.push((m as u32, o as u32)); }
                }
                _ => {}
            }
        }
        // Each type with those right under it, and the methods that count.
        let mut under: FxHashMap<usize, Vec<(usize, Option<Vec<usize>>)>> = FxHashMap::default();
        for u in &types {
            for (e, k) in g.inc(*u).filter(|(e, k)| k != u && matches!(e.kind, EdgeKind::Extends | EdgeKind::Implements)) {
                t.ups.entry(k).or_default().push(*u);
                // Embedding a struct shares its methods but replaces none.
                if g.at(k).lang() == "go" && !contract(kind(g, *u)) { continue; }
                // In `impl Trait for Type` they are in the block.
                let block = blocks.get(e.path()).and_then(|v| v.iter().find(|b| b.0 <= e.start && e.end <= b.1)).map(|b| inside(b.2).filter(member).collect());
                under.entry(*u).or_default().push((k, block));
            }
        }
        // Structural subtypes: always in Go, elsewhere where none is declared.
        let mut with: FxHashMap<(&str, &str), Vec<usize>> = FxHashMap::default();
        let interfaces: Vec<usize> = types.iter().copied().filter(|x| kind(g, *x) == SymbolKind::Interface && (g.at(*x).lang() == "go" || !under.contains_key(x))).collect();
        let asked: FxHashMap<usize, Vec<usize>> = interfaces.iter().map(|i| (*i, t.all(*i))).filter(|x| x.1.iter().any(|m| kind(g, *m).is_callable())).collect();
        let names: FxHashSet<(&str, &str)> = asked.iter().flat_map(|(i, v)| v.iter().map(|m| (g.at(*i).lang(), g.at(*m).name()))).collect();
        for x in types.iter().filter(|x| !matches!(kind(g, **x), SymbolKind::Interface | SymbolKind::TypeAlias)) {
            for m in t.all(*x) { let k = (g.at(*x).lang(), g.at(m).name()); if names.contains(&k) { with.entry(k).or_default().push(*x); } }
        }
        let fits = |asked: usize, has: usize| {
            let (a, b) = (g.at(asked), g.at(has));
            match (arity(a.signature(), a.name()), arity(b.signature(), b.name())) { (Some(x), Some(y)) => if a.lang() == "go" { x == y } else { y <= x || b.signature().contains("...") || a.signature().contains("...") }, _ => true }
        };
        for (i, want) in &asked {
            let lang = g.at(*i).lang();
            let needed: Vec<usize> = want.iter().copied().filter(|m| kind(g, *m).is_callable()).collect();
            let mut all: Vec<&[usize]> = needed.iter().map(|m| with.get(&(lang, g.at(*m).name())).map_or(&[][..], |v| v)).collect();
            all.sort_by_key(|v| v.len());
            let Some((few, rest)) = all.split_first() else { continue };
            for k in few.iter().filter(|k| rest.iter().all(|v| v.contains(k))) {
                let has = t.all(*k);
                if needed.iter().all(|m| has.iter().any(|h| g.at(*h).name() == g.at(*m).name() && fits(*m, *h))) { under.entry(*i).or_default().push((*k, Some(has))); }
            }
        }
        let mut below = vec![];
        let mut link = |m: usize, o: usize| if o != m && kind(g, o).is_callable() && g.at(o).name() == g.at(m).name() { below.push((m as u32, o as u32)) };
        for top in under.keys() {
            let mine = t.own.get(top).cloned().unwrap_or_default();
            if mine.is_empty() { continue; }
            let (mut todo, mut seen) = (vec![*top], FxHashSet::from_iter([*top]));
            while let Some(k) = todo.pop() {
                for (low, methods) in under.get(&k).into_iter().flatten() {
                    // What a class inherits can also be what the interface runs.
                    let has = match methods { Some(m) => m.clone(), None if contract(kind(g, *top)) => t.all(*low), None => t.own.get(low).cloned().unwrap_or_default() };
                    for m in &mine { for o in &has { link(*m, *o); } }
                    if seen.insert(*low) { todo.push(*low); }
                }
            }
        }
        // `const w: Wire = { send() {} }`: the type stands with the holder.
        for (o, holder) in &held {
            for (_, ty) in g.out(*holder as usize).filter(|(e, _)| e.kind == EdgeKind::HasType) { for m in t.all(ty) { link(m, *o as usize); } }
        }
        let turned = |v: &[(u32, u32)]| v.iter().map(|(a, b)| (*b, *a)).collect();
        Dispatch { above: Pairs::new(turned(&below)), below: Pairs::new(below), holds: Pairs::new(turned(&held)), held: Pairs::new(held) }
    }
}

#[cfg(test)]
mod tests {
    use super::arity;
    #[test]
    fn parameters() {
        for (s, n, want) in [("func (o One) Run(x int, f func(a, b int) error) error", "Run", Some(2)), ("send(x: number): void", "send", Some(1)), ("close()", "close", Some(0)), ("run: (a: Map<string, X>, b: (c, d) => void) => void", "run", Some(2)), ("f(a,\n b,\n)", "f", Some(2)), ("title = 1", "title", None)] { assert_eq!(arity(s, n), want, "{s}"); }
    }
}
