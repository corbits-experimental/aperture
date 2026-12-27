//! Dynamic dispatch, resolved by class hierarchy analysis: which methods can
//! run where a method of a supertype is called. Subtypes are nominal
//! (`extends`, `implements`, `impl … for`, embedding) or, where a language
//! allows it, structural: a type or an object that has every method of an
//! interface. The result over-approximates, so whoever shows such a link
//! calls it possible, not certain.

use crate::*;
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet, FxHasher};
use std::hash::{Hash, Hasher};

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
pub struct Dispatch { below: Pairs, above: Pairs, holds: Pairs, held: Pairs, /// See `fits`.
    fits: Vec<(u32, u32, bool)>, /// See `open`.
    open: Vec<u32> }

fn kind(g: &CodeGraph, i: usize) -> SymbolKind { SymbolKind::parse(g.at(i).sub()).unwrap_or(SymbolKind::Other) }
fn contract(k: SymbolKind) -> bool { matches!(k, SymbolKind::Interface | SymbolKind::Trait) }
/// What a member is to who asks for it.
#[derive(Clone, Copy, PartialEq)]
enum Role { Function, Data, /// Data that runs code when read.
    Getter, Unknown }
fn role(g: &CodeGraph, m: usize) -> Role {
    let n = g.at(m);
    let (s, name) = (n.signature(), n.name());
    if kind(g, m).is_callable() { return if s.split(name).next().is_some_and(|b| b.split_whitespace().any(|w| w == "get")) { Role::Getter } else { Role::Function }; }
    let Some(said) = s.find(name).map(|i| s[i + name.len()..].trim_start_matches(['?', '!']).trim_start()).and_then(|s| s.strip_prefix(':')).map(str::trim_start) else { return if s.contains("=>") { Role::Function } else { Role::Unknown } };
    if said.starts_with(['{', '[', '"', '\'']) { return Role::Data; }
    if said.contains("=>") { return Role::Function; }
    let word = said.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or("");
    if matches!(word, "string" | "number" | "boolean" | "bigint" | "symbol" | "readonly" | "null" | "undefined" | "true" | "false") { return Role::Data; }
    // In an object it is the value that follows, and what a name holds is not known.
    if g.inc(m).any(|(e, h)| e.kind == EdgeKind::Contains && g.at(h).kind == NodeKind::Symbol && !kind(g, h).is_type()) { return Role::Unknown; }
    // One name can stand for the type of a function; what is made of others is data.
    let rest = said[word.len()..].trim_start();
    if word.is_empty() || !(rest.is_empty() || rest.starts_with([';', ',', '='])) { return Role::Data; }
    match g.out(m).filter(|(e, _)| e.kind == EdgeKind::HasType && e.best()).map(|x| x.1).find(|t| g.at(*t).name() == word) {
        Some(t) if kind(g, t) == SymbolKind::TypeAlias && g.at(t).signature().split_once('=').is_some_and(|(_, v)| !v.trim_start().starts_with('{') && v.contains("=>")) => Role::Function,
        Some(_) => Role::Data,
        None => Role::Unknown,
    }
}
/// What a function of Go takes and gives back, each as the last name of its
/// type, for in Go a method only fits if all are the same. None if it cannot
/// be read from the signature.
/// What follows the name that a signature declares. A receiver before it can
/// have the same: `func (w word) word()`.
fn after<'a>(signature: &'a str, name: &str) -> Option<&'a str> {
    let part = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let whole = || signature.match_indices(name).map(|(i, _)| (&signature[..i], &signature[i + name.len()..])).filter(|(a, b)| !a.ends_with(part) && !b.starts_with(part)).map(|x| x.1);
    whole().find(|r| r.trim_start().starts_with(['(', '[', '<'])).or_else(|| whole().next()).or_else(|| Some(&signature[signature.find(name)? + name.len()..]))
}
fn types_of(signature: &str, name: &str) -> Option<(Vec<String>, Vec<String>)> {
    if signature.contains(['…', '`', '/']) { return None; }
    let list = after(signature, name)?.trim_start();
    let list = list.strip_prefix('(')?;
    let mut open = 1;
    let end = list.char_indices().find(|(_, c)| { match c { '(' => open += 1, ')' => open -= 1, _ => {} } open == 0 })?.0;
    let gives = list[end + 1..].trim().trim_end_matches('{').trim();
    let gives = gives.strip_prefix('(').and_then(|r| r.strip_suffix(')')).unwrap_or(gives);
    let read = |s: &str| -> Option<Vec<String>> {
        let (mut parts, mut open, mut from) = (vec![], 0i32, 0);
        for (i, c) in s.char_indices() { match c { '(' | '[' | '{' => open += 1, ')' | ']' | '}' => open -= 1, ',' if open == 0 => { parts.push(s[from..i].trim()); from = i + 1; } _ => {} } }
        parts.push(s[from..].trim());
        parts.retain(|p| !p.is_empty());
        // `a, b string`: a name stands before its type, or before the next.
        fn named(p: &str) -> Option<&str> { p.split_once(char::is_whitespace).filter(|(n, _)| *n != "chan" && n.chars().all(|c| c.is_alphanumeric() || c == '_')).map(|x| x.1.trim()) }
        let mut out: Vec<String> = vec![];
        let any = parts.iter().any(|p| named(p).is_some());
        let mut next = "";
        for p in parts.iter().rev() {
            if any { if let Some(t) = named(p) { next = t; } } else { next = p; }
            // The names in the type of a function count for nothing, but differ.
            if next.contains("func(") || next.contains("struct{") || next.contains("interface{") && next != "interface{}" { return None; }
            let (mut t, mut word) = (String::new(), String::new());
            for c in next.chars().chain([' ']) {
                if c.is_alphanumeric() || c == '_' { word.push(c); continue; }
                if c != '.' || word.is_empty() { t += match word.as_str() { "byte" => "uint8", "rune" => "int32", w => w }; if !c.is_whitespace() { t.push(c); } }
                word.clear();
            }
            out.push(t.replace("interface{}", "any"));
        }
        out.reverse();
        Some(out)
    };
    Some((read(&list[..end])?, read(gives)?))
}
/// Whether two functions of Go may give back the same: not if it is a
/// different number of things, or `string` in one and `int` in the other.
fn gives_same(a: &str, m: &str, b: &str, n: &str) -> bool {
    const BASIC: &[&str] = &["bool", "error", "string", "int", "int8", "int16", "int32", "int64", "uint", "uint8", "uint16", "uint32", "uint64", "uintptr", "float32", "float64", "complex64", "complex128"];
    let all = |s: &str, name: &str| -> Option<Vec<String>> {
        let list = after(s, name)?;
        let list = &list[list.find('(')?..];
        let mut open = 0;
        let end = list.char_indices().find(|(_, c)| { match c { '(' => open += 1, ')' => open -= 1, _ => {} } open == 0 })?.0;
        let r = list[end + 1..].trim().trim_end_matches('{').trim();
        if r.contains(['…', '`', '/']) { return None; }
        let r = r.strip_prefix('(').and_then(|r| r.strip_suffix(')')).unwrap_or(r);
        if r.contains(['(', '[', '{']) { return None; }
        Some(r.split(',').map(str::trim).filter(|p| !p.is_empty()).map(|p| match p.rsplit(' ').next().unwrap_or(p) { "byte" => "uint8", "rune" => "int32", t => t }.to_string()).collect())
    };
    let (Some(x), Some(y)) = (all(a, m), all(b, n)) else { return true };
    let basic = |t: &String| BASIC.contains(&t.as_str());
    x.len() == y.len() && x.iter().zip(&y).all(|(x, y)| x == y || !basic(x) || !basic(y))
}
/// How many parameters a signature lists after the name, if it has a list.
fn arity(signature: &str, name: &str) -> Option<usize> {
    let rest = after(signature, name)?;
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

    /// Which types have all that an interface or object type asks for without
    /// saying that they are one, and if that is certain.
    pub fn fits(&self) -> impl Iterator<Item = (usize, usize, bool)> + '_ { self.fits.iter().map(|x| (x.0 as usize, x.1 as usize, x.2)) }

    /// Types of Go that embed something from outside the project: which methods
    /// they have from there is not known.
    pub fn open(&self) -> &[u32] { &self.open }

    pub fn new(g: &CodeGraph) -> Dispatch {
        let folder = |i: usize| g.at(i).path().rsplit_once('/').map_or("", |p| p.0);
        let inside = |i: usize| g.out(i).filter(|(e, _)| e.kind == EdgeKind::Contains).map(|x| x.1);
        let member = |m: &usize| { let k = kind(g, *m); k.is_callable() && k != SymbolKind::Constructor || matches!(k, SymbolKind::Property | SymbolKind::Field) };
        // One look at every symbol, on all cores; what follows goes in order.
        let some: Vec<(usize, SymbolKind)> = g.par_nodes().filter(|(_, n)| n.kind == NodeKind::Symbol).filter_map(|(i, n)| SymbolKind::parse(n.sub()).filter(|k| k.is_type() || matches!(k, SymbolKind::Impl | SymbolKind::Method | SymbolKind::Property)).map(|k| (i, k))).collect();
        let types: Vec<usize> = some.iter().filter(|x| x.1.is_type()).map(|x| x.0).collect();
        let mut t = Types { g, own: types.iter().map(|t| (*t, inside(*t).filter(member).collect())).collect(), ups: Default::default() };
        // Of several with one name the first by place: rows have no fixed order.
        let place = |i: usize| { let n = g.at(i); (n.path(), n.start) };
        let mut by_name: FxHashMap<(&str, &str), usize> = FxHashMap::default();
        for t in &types { by_name.entry((folder(*t), g.at(*t).name())).and_modify(|k| if place(*t) < place(*k) { *k = *t }).or_insert(*t); }
        // Implementation blocks by file, to find the one a link stands in.
        let mut blocks: FxHashMap<&str, Vec<(u32, u32, usize)>> = FxHashMap::default();
        let mut held = vec![];
        for (m, _) in some.iter().filter(|x| x.1 == SymbolKind::Impl) { let n = g.at(*m); blocks.entry(n.path()).or_default().push((n.start, n.end, *m)); }
        let methods: Vec<(usize, Option<usize>, Option<usize>)> = some.par_iter().filter(|x| x.1 == SymbolKind::Method).map(|(m, _)| {
            // A method can be in another file than its type.
            let of = g.at(*m).qname().rsplit_once('.').and_then(|(of, _)| by_name.get(&(folder(*m), of)).copied());
            let owner = g.inc(*m).find(|(e, _)| e.kind == EdgeKind::Contains).map(|x| x.1).filter(|o| g.at(*o).kind == NodeKind::Symbol);
            (*m, of, owner.filter(|o| !kind(g, *o).is_type() && kind(g, *o) != SymbolKind::Impl && !by_name.contains_key(&(folder(*m), g.at(*o).qname()))))
        }).collect();
        for (m, of, owner) in methods {
            if let Some(v) = of.and_then(|x| t.own.get_mut(&x)) && !v.contains(&m) { v.push(m); }
            if let Some(o) = owner { held.push((m as u32, o as u32)); }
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
        // Structural subtypes: always in Go, elsewhere where none is declared,
        // and always for objects, which declare nothing. In TypeScript an alias
        // of an object type is as good as an interface.
        let go = |i: usize| g.at(i).lang() == "go";
        let role = |m: usize| if go(m) { Role::Function } else { role(g, m) };
        let optional = |m: usize| { let n = g.at(m); !go(m) && n.signature().find(n.name()).is_some_and(|i| n.signature()[i + n.name().len()..].starts_with('?')) };
        let asked: FxHashMap<usize, Vec<usize>> = types.iter().copied().filter(|x| match kind(g, *x) { SymbolKind::Interface => true, SymbolKind::TypeAlias => !go(*x) && g.at(*x).lang() != "rust", _ => false })
            .map(|i| (i, t.all(i))).filter(|x| !x.1.is_empty()).collect();
        let names: FxHashSet<(&str, &str)> = asked.iter().flat_map(|(i, v)| v.iter().map(|m| (g.at(*i).lang(), g.at(*m).name()))).collect();
        // The functions in the value of a definition, by what they are asked
        // for: `{ stop, run: start }` runs `stop` and `start`.
        let mut object: FxHashMap<usize, Vec<(&str, usize)>> = FxHashMap::default();
        for (o, h) in &held { let n = g.at(*o as usize); object.entry(*h as usize).or_default().push((n.name(), *o as usize)); }
        let properties: Vec<usize> = some.par_iter().filter(|x| x.1 == SymbolKind::Property).map(|x| x.0).filter(|p| { let n = g.at(*p); names.contains(&(n.lang(), n.name())) }).collect();
        for p in &properties {
            let (p, n) = (*p, g.at(*p));
            let Some(h) = g.inc(p).find(|(e, _)| e.kind == EdgeKind::Contains).map(|x| x.1).filter(|h| g.at(*h).kind == NodeKind::Symbol && !kind(g, *h).is_type()) else { continue };
            if let Some((_, f)) = g.out(h).chain(g.out(p)).find(|(e, f)| e.kind == EdgeKind::References && e.path() == n.path() && e.end == n.end && e.start >= n.start && kind(g, *f).is_callable()) { object.entry(h).or_default().push((n.name(), f)); }
        }
        // What it holds besides.
        for p in &properties {
            let (p, n) = (*p, g.at(*p));
            if let Some(v) = g.inc(p).find(|(e, _)| e.kind == EdgeKind::Contains).and_then(|x| object.get_mut(&x.1)) && !v.iter().any(|x| x.0 == n.name()) { v.push((n.name(), p)); }
        }
        let mut with: FxHashMap<(&str, &str), Vec<usize>> = FxHashMap::default();
        let mut of = vec![];
        for x in types.iter().filter(|x| !contract(kind(g, **x)) && (go(**x) || kind(g, **x) != SymbolKind::TypeAlias)) {
            of.push(*x);
        }
        let has: Vec<Vec<(&str, &str)>> = of.par_iter().map(|x| t.all(*x).into_iter().map(|m| (g.at(*x).lang(), g.at(m).name())).filter(|k| names.contains(k)).collect()).collect();
        for (x, has) in of.iter().zip(has) { for k in has { with.entry(k).or_default().push(*x); } }
        for (h, v) in &object { for (n, _) in v { let k = (g.at(*h).lang(), *n); if names.contains(&k) { with.entry(k).or_default().push(*h); } } }
        with.par_iter_mut().for_each(|(_, v)| { v.sort_unstable(); v.dedup(); });
        // Names are compared very often and seldom the same: a number tells
        // most of them apart. 0 says that it is not known.
        let mut keys = vec![0u32; g.len()];
        for m in t.own.values().flatten() { let mut h = FxHasher::default(); g.at(*m).name().hash(&mut h); keys[*m] = (h.finish() >> 32) as u32 | 1; }
        let same = |a: usize, b: usize| (keys[a] == keys[b] || keys[a] == 0 || keys[b] == 0) && g.at(a).name() == g.at(b).name();
        // `type A = B` is the same type under another name.
        let alias: FxHashSet<&str> = types.iter().filter(|t| go(**t) && g.at(**t).signature().contains(" = ")).map(|t| g.at(*t).name()).collect();
        // Whether two methods of Go have the same type, if that can be told.
        let equal = |a: usize, b: usize| -> Option<bool> {
            let (m, n) = (g.at(a), g.at(b));
            if m.signature() == n.signature() { return Some(true); }
            let (x, y) = (types_of(m.signature(), m.name())?, types_of(n.signature(), n.name())?);
            if x == y { return Some(true); }
            let odd = |v: &[String]| v.iter().any(|t| t.split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| w.len() == 1 || alias.contains(w)));
            if [&x.0, &x.1, &y.0, &y.1].iter().any(|v| odd(v)) { None } else { Some(false) }
        };
        let fits = |asked: usize, has: usize| {
            let (a, b) = (g.at(asked), g.at(has));
            if go(asked) {
                // A field is no method there, whatever its type.
                if !kind(g, has).is_callable() { return false; }
                // Only the same package can have a method that is not exported.
                if a.name().starts_with(|c: char| !c.is_uppercase()) && folder(asked) != folder(has) { return false; }
                if equal(asked, has) == Some(false) { return false; }
            }
            match (role(asked), role(has)) { (Role::Function, Role::Data | Role::Getter) | (Role::Data, Role::Function) => return false, (Role::Function, Role::Function) => {}, _ => return true }
            match (arity(a.signature(), a.name()), arity(b.signature(), b.name())) { (Some(x), Some(y)) => if a.lang() == "go" { x == y && gives_same(a.signature(), a.name(), b.signature(), b.name()) } else { y <= x || b.signature().contains("...") || a.signature().contains("...") }, _ => true }
        };
        type Fit = (Vec<(usize, usize)>, Vec<(usize, Option<Vec<usize>>)>);
        let found: Vec<(usize, Fit)> = asked.par_iter().map(|(i, want)| {
            let (mut objects, mut like): Fit = Default::default();
            let lang = g.at(*i).lang();
            let needed: Vec<usize> = want.iter().copied().filter(|m| !optional(*m)).collect();
            // Where nothing is required, what has one of them will do.
            if needed.is_empty() {
                let some: FxHashSet<usize> = want.iter().flat_map(|m| with.get(&(lang, g.at(*m).name())).into_iter().flatten()).copied().collect();
                for k in some { if let Some(v) = object.get(&k) { let hit: Vec<_> = want.iter().filter_map(|m| Some((*m, v.iter().find(|x| x.0 == g.at(*m).name())?.1))).collect(); if hit.iter().all(|(m, o)| fits(*m, *o)) { objects.extend(hit); } } }
                return (*i, (objects, like));
            }
            let mut all: Vec<&[usize]> = needed.iter().map(|m| with.get(&(lang, g.at(*m).name())).map_or(&[][..], |v| v)).collect();
            all.sort_by_key(|v| v.len());
            let Some((few, rest)) = all.split_first() else { return (*i, (objects, like)) };
            for k in few.iter().filter(|k| rest.iter().all(|v| v.binary_search(k).is_ok())) {
                if let Some(v) = object.get(k) {
                    let of = |m: usize| v.iter().find(|x| x.0 == g.at(m).name()).map(|x| x.1);
                    if needed.iter().all(|m| of(*m).is_some_and(|o| fits(*m, o))) { objects.extend(want.iter().filter_map(|m| Some((*m, of(*m)?)))); }
                    continue;
                }
                if !go(*i) && under.contains_key(i) { continue; }
                let has = t.all(*k);
                if needed.iter().all(|m| has.iter().any(|h| same(*h, *m) && fits(*m, *h))) { like.push((*k, Some(has))); }
            }
            (*i, (objects, like))
        }).collect();
        // What an interface takes over from outside is not known.
        // `type List[T any]` has type parameters, `type Bytes []byte` has none.
        let generic = |i: usize| { let n = g.at(i); n.signature().split_once(n.name()).is_some_and(|x| x.1.starts_with('[')) };
        let known = |i: usize| {
            let embeds = g.at(i).attrs().split_once("\"embeds\":").map_or(0, |x| x.1.split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse().ok()).unwrap_or(0));
            t.ups.get(&i).map_or(0, |v| v.len()) >= embeds
        };
        let whole = |i: usize| go(i) && !generic(i) && known(i);
        let open = types.iter().filter(|i| go(**i) && kind(g, **i) == SymbolKind::Struct && !known(**i)).map(|i| *i as u32).collect();
        let mut fitting: Vec<(u32, u32, bool)> = found.par_iter().flat_map_iter(|(i, (_, like))| {
            let ups = |i: usize| { let mut v = vec![i]; let mut n = 0; while n < v.len() { for u in t.ups.get(&v[n]).into_iter().flatten() { if !v.contains(u) { v.push(*u); } } n += 1; } v };
            let firm = ups(*i).into_iter().all(whole);
            let want = &asked[i];
            like.iter().map(move |(k, has)| (*k as u32, *i as u32, firm && !generic(*k) && want.iter().all(|m| has.iter().flatten().any(|h| same(*h, *m) && equal(*m, *h) == Some(true))))).collect::<Vec<_>>()
        }).collect();
        fitting.sort_unstable();
        let mut objects: Vec<(usize, usize)> = vec![];
        for (i, (o, like)) in found { objects.extend(o); if !like.is_empty() { under.entry(i).or_default().extend(like); } }
        let mut below: Vec<(u32, u32)> = objects.iter().filter(|(m, o)| m != o && kind(g, *o).is_callable()).map(|(m, o)| (*m as u32, *o as u32)).collect();
        let linked = |m: usize, o: usize| o != m && same(o, m) && kind(g, o).is_callable();
        below.par_extend(under.par_iter().flat_map_iter(|(top, _)| {
            let mut below: Vec<(u32, u32)> = vec![];
            let mine = t.own.get(top).cloned().unwrap_or_default();
            if mine.is_empty() { return below; }
            let (mut todo, mut seen) = (vec![*top], FxHashSet::from_iter([*top]));
            while let Some(k) = todo.pop() {
                for (low, methods) in under.get(&k).into_iter().flatten() {
                    // What a class inherits can also be what the interface runs.
                    let has = match methods { Some(m) => m.clone(), None if contract(kind(g, *top)) => t.all(*low), None => t.own.get(low).cloned().unwrap_or_default() };
                    for m in &mine { below.extend(has.iter().filter(|o| linked(*m, **o)).map(|o| (*m as u32, *o as u32))); }
                    if seen.insert(*low) { todo.push(*low); }
                }
            }
            below
        }));
        // `const w: Wire = { send() {} }`: the type stands with the holder.
        for (o, holder) in &held {
            for (_, ty) in g.out(*holder as usize).filter(|(e, _)| e.kind == EdgeKind::HasType) { below.extend(t.all(ty).into_iter().filter(|m| linked(*m, *o as usize)).map(|m| (m as u32, *o))); }
        }
        let turned = |v: &[(u32, u32)]| v.iter().map(|(a, b)| (*b, *a)).collect();
        Dispatch { above: Pairs::new(turned(&below)), below: Pairs::new(below), holds: Pairs::new(turned(&held)), held: Pairs::new(held), fits: fitting, open }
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
