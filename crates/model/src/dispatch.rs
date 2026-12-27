//! Dynamic dispatch, resolved by class hierarchy analysis: which methods can
//! run where a method of a supertype is called. Subtypes are nominal
//! (`extends`, `implements`, `impl … for`, embedding) or, where a language
//! allows it, structural: a type or an object that has every method of an
//! interface. The result over-approximates, so whoever shows such a link
//! calls it possible, not certain.

use crate::signatures::{arity, gives_same, types_of};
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
fn folder(g: &CodeGraph, i: usize) -> &str { g.at(i).path().rsplit_once('/').map_or("", |p| p.0) }
fn holder_of(g: &CodeGraph, i: usize) -> Option<usize> { g.inc(i).find(|(e, _)| e.kind == EdgeKind::Contains).map(|x| x.1) }
fn members(g: &CodeGraph, i: usize) -> impl Iterator<Item = usize> + '_ {
    g.out(i).filter(|(e, _)| e.kind == EdgeKind::Contains).map(|x| x.1)
        .filter(|m| { let k = kind(g, *m); k.is_callable() && k != SymbolKind::Constructor || matches!(k, SymbolKind::Property | SymbolKind::Field) })
}

/// What the code says of types and what is in them.
struct Hierarchy<'g> {
    g: &'g CodeGraph,
    /// How types of each language relate; few, so that a list is enough.
    subtyping: Vec<(&'g str, Subtyping)>,
    symbols: Vec<(usize, SymbolKind)>,
    types: Vec<usize>,
    /// Members by type, those in other files too.
    own: FxHashMap<usize, Vec<usize>>,
    ups: FxHashMap<usize, Vec<usize>>,
    /// Each type with those right under it, and the methods that count, if
    /// not all do.
    under: FxHashMap<usize, Vec<(usize, Option<Vec<usize>>)>>,
    /// Functions in the value of a definition, and that definition.
    held: Vec<(u32, u32)>,
    /// Names are compared very often and seldom the same: a number tells most
    /// of them apart. 0 says that it is not known.
    keys: Vec<u32>,
}
impl<'g> Hierarchy<'g> {
    fn declared(g: &'g CodeGraph, semantics: &dyn Fn(&str) -> &'static Semantics) -> Self {
        let mut subtyping: Vec<(&str, Subtyping)> = vec![];
        for (_, n) in g.files() { if !subtyping.iter().any(|s| s.0 == n.lang()) { subtyping.push((n.lang(), semantics(n.lang()).subtyping)); } }
        // One look at every symbol, on all cores; what follows goes in order.
        let symbols: Vec<(usize, SymbolKind)> = g.par_nodes().filter(|(_, n)| n.kind == NodeKind::Symbol).filter_map(|(i, n)| SymbolKind::parse(n.sub()).filter(|k| k.is_type() || matches!(k, SymbolKind::Impl | SymbolKind::Method | SymbolKind::Property)).map(|k| (i, k))).collect();
        let types: Vec<usize> = symbols.iter().filter(|x| x.1.is_type()).map(|x| x.0).collect();
        let own = types.iter().map(|t| (*t, members(g, *t).collect())).collect();
        let mut h = Hierarchy { g, subtyping, symbols, types, own, ups: Default::default(), under: Default::default(), held: vec![], keys: vec![0; g.len()] };
        h.add_methods();
        h.add_subtypes();
        for m in h.own.values().flatten() { let mut s = FxHasher::default(); g.at(*m).name().hash(&mut s); h.keys[*m] = (s.finish() >> 32) as u32 | 1; }
        h
    }
    fn subtyping(&self, i: usize) -> Subtyping { let l = self.g.at(i).lang(); self.subtyping.iter().find(|s| s.0 == l).map_or(Subtyping::Nominal, |s| s.1) }
    fn by_methods(&self, i: usize) -> bool { self.subtyping(i) == Subtyping::MethodSets }
    /// Methods that stand outside of their type or in no type at all.
    fn add_methods(&mut self) {
        let g = self.g;
        // Of several with one name the first by place: rows have no fixed order.
        let place = |i: usize| { let n = g.at(i); (n.path(), n.start) };
        let mut by_name: FxHashMap<(&str, &str), usize> = FxHashMap::default();
        for t in &self.types { by_name.entry((folder(g, *t), g.at(*t).name())).and_modify(|k| if place(*t) < place(*k) { *k = *t }).or_insert(*t); }
        let methods: Vec<(usize, Option<usize>, Option<usize>)> = self.symbols.par_iter().filter(|x| x.1 == SymbolKind::Method).map(|(m, _)| {
            // A method can be in another file than its type.
            let of = g.at(*m).qname().rsplit_once('.').and_then(|(of, _)| by_name.get(&(folder(g, *m), of)).copied());
            let owner = holder_of(g, *m).filter(|o| g.at(*o).kind == NodeKind::Symbol);
            (*m, of, owner.filter(|o| !kind(g, *o).is_type() && kind(g, *o) != SymbolKind::Impl && !by_name.contains_key(&(folder(g, *m), g.at(*o).qname()))))
        }).collect();
        for (m, of, owner) in methods {
            if let Some(v) = of.and_then(|x| self.own.get_mut(&x)) && !v.contains(&m) { v.push(m); }
            if let Some(o) = owner { self.held.push((m as u32, o as u32)); }
        }
    }
    fn add_subtypes(&mut self) {
        let g = self.g;
        // Implementation blocks by file, to find the one a link stands in.
        let mut blocks: FxHashMap<&str, Vec<(u32, u32, usize)>> = FxHashMap::default();
        for (m, _) in self.symbols.iter().filter(|x| x.1 == SymbolKind::Impl) { let n = g.at(*m); blocks.entry(n.path()).or_default().push((n.start, n.end, *m)); }
        for u in &self.types {
            for (e, k) in g.inc(*u).filter(|(e, k)| k != u && matches!(e.kind, EdgeKind::Extends | EdgeKind::Implements)) {
                self.ups.entry(k).or_default().push(*u);
                // Embedding a struct shares its methods but replaces none.
                if self.by_methods(k) && !contract(kind(g, *u)) { continue; }
                // In `impl Trait for Type` they are in the block.
                let block = blocks.get(e.path()).and_then(|v| v.iter().find(|b| b.0 <= e.start && e.end <= b.1)).map(|b| members(g, b.2).collect());
                self.under.entry(*u).or_default().push((k, block));
            }
        }
    }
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
    /// It and all above it.
    fn supertypes(&self, i: usize) -> Vec<usize> {
        let (mut v, mut n) = (vec![i], 0);
        while n < v.len() { for u in self.ups.get(&v[n]).into_iter().flatten() { if !v.contains(u) { v.push(*u); } } n += 1; }
        v
    }
    /// Whether all that a type embeds is in the project.
    fn embeds_known(&self, i: usize) -> bool {
        let embeds = self.g.at(i).attrs().split_once("\"embeds\":").map_or(0, |x| x.1.split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse().ok()).unwrap_or(0));
        self.ups.get(&i).map_or(0, |v| v.len()) >= embeds
    }
    fn same_name(&self, a: usize, b: usize) -> bool { let k = &self.keys; (k[a] == k[b] || k[a] == 0 || k[b] == 0) && self.g.at(a).name() == self.g.at(b).name() }
    fn replaces(&self, o: usize, m: usize) -> bool { o != m && self.same_name(o, m) && kind(self.g, o).is_callable() }
    /// Each method of `top` with what can run in its place further down.
    fn below(&self, top: usize) -> Vec<(u32, u32)> {
        let mut below = vec![];
        let mine = self.own.get(&top).map_or(&[][..], |v| v);
        if mine.is_empty() { return below; }
        let (mut todo, mut seen) = (vec![top], FxHashSet::from_iter([top]));
        while let Some(k) = todo.pop() {
            for (low, methods) in self.under.get(&k).into_iter().flatten() {
                // What a class inherits can also be what the interface runs.
                let has = match methods { Some(m) => m.clone(), None if contract(kind(self.g, top)) => self.all(*low), None => self.own.get(low).cloned().unwrap_or_default() };
                for m in mine { below.extend(has.iter().filter(|o| self.replaces(**o, *m)).map(|o| (*m as u32, *o as u32))); }
                if seen.insert(*low) { todo.push(*low); }
            }
        }
        below
    }
}

/// Structural subtypes, in languages that have them: by method sets always,
/// else where none is declared, and always for objects, which declare nothing.
struct Structural<'h, 'g> {
    g: &'g CodeGraph,
    h: &'h Hierarchy<'g>,
    /// What each interface or object type asks for.
    asked: FxHashMap<usize, Vec<usize>>,
    /// The functions in the value of a definition, by what they are asked
    /// for: `{ stop, run: start }` runs `stop` and `start`.
    objects: FxHashMap<usize, Vec<(&'g str, usize)>>,
    /// Types and objects by language and what they have, if anyone asks for it.
    with: FxHashMap<(&'g str, &'g str), Vec<usize>>,
    /// Of languages with method sets: `type A = B` is the same type under
    /// another name.
    alias: FxHashSet<&'g str>,
}
/// What fits an interface: methods with what an object has for them, and types
/// with their members.
#[derive(Default)]
struct Fit { objects: Vec<(usize, usize)>, types: Vec<(usize, Vec<usize>)> }

impl<'h, 'g> Structural<'h, 'g> {
    fn new(h: &'h Hierarchy<'g>) -> Self {
        let g = h.g;
        let asked: FxHashMap<usize, Vec<usize>> = h.types.iter().copied().filter(|x| match h.subtyping(*x) { Subtyping::Nominal => false, Subtyping::Structural => matches!(kind(g, *x), SymbolKind::Interface | SymbolKind::TypeAlias), Subtyping::MethodSets => kind(g, *x) == SymbolKind::Interface })
            .map(|i| (i, h.all(i))).filter(|x| !x.1.is_empty()).collect();
        let names: FxHashSet<(&str, &str)> = asked.iter().flat_map(|(i, v)| v.iter().map(|m| (g.at(*i).lang(), g.at(*m).name()))).collect();
        let objects = objects(h, &names);
        let of: Vec<usize> = h.types.iter().copied().filter(|x| !contract(kind(g, *x)) && match h.subtyping(*x) { Subtyping::Nominal => false, Subtyping::Structural => kind(g, *x) != SymbolKind::TypeAlias, Subtyping::MethodSets => true }).collect();
        let has: Vec<Vec<(&str, &str)>> = of.par_iter().map(|x| h.all(*x).into_iter().map(|m| (g.at(*x).lang(), g.at(m).name())).filter(|k| names.contains(k)).collect()).collect();
        let mut with: FxHashMap<(&str, &str), Vec<usize>> = FxHashMap::default();
        for (x, has) in of.iter().zip(has) { for k in has { with.entry(k).or_default().push(*x); } }
        for (o, v) in &objects { for (n, _) in v { let k = (g.at(*o).lang(), *n); if names.contains(&k) { with.entry(k).or_default().push(*o); } } }
        with.par_iter_mut().for_each(|(_, v)| { v.sort_unstable(); v.dedup(); });
        let alias = h.types.iter().filter(|t| h.by_methods(**t) && g.at(**t).signature().contains(" = ")).map(|t| g.at(*t).name()).collect();
        Structural { g, h, asked, objects, with, alias }
    }
    fn role(&self, m: usize) -> Role { if self.h.by_methods(m) { Role::Function } else { role(self.g, m) } }
    fn is_optional(&self, m: usize) -> bool { let n = self.g.at(m); !self.h.by_methods(m) && n.signature().find(n.name()).is_some_and(|i| n.signature()[i + n.name().len()..].starts_with('?')) }
    /// Whether two methods have the same type, if that can be told.
    fn same_type(&self, a: usize, b: usize) -> Option<bool> {
        let (m, n) = (self.g.at(a), self.g.at(b));
        if m.signature() == n.signature() { return Some(true); }
        let (x, y) = (types_of(m.signature(), m.name())?, types_of(n.signature(), n.name())?);
        if x == y { return Some(true); }
        let odd = |v: &[String]| v.iter().any(|t| t.split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| w.len() == 1 || self.alias.contains(w)));
        if [&x.0, &x.1, &y.0, &y.1].iter().any(|v| odd(v)) { None } else { Some(false) }
    }
    /// Whether a member can be what is asked for, going by all but its name.
    fn fits(&self, asked: usize, has: usize) -> bool {
        let g = self.g;
        let (a, b) = (g.at(asked), g.at(has));
        let exactly = self.h.by_methods(asked);
        if exactly {
            // A field is no method there, whatever its type.
            if !kind(g, has).is_callable() { return false; }
            // Only the same package can have a method that is not exported.
            if a.name().starts_with(|c: char| !c.is_uppercase()) && folder(g, asked) != folder(g, has) { return false; }
            if self.same_type(asked, has) == Some(false) { return false; }
        }
        match (self.role(asked), self.role(has)) { (Role::Function, Role::Data | Role::Getter) | (Role::Data, Role::Function) => return false, (Role::Function, Role::Function) => {}, _ => return true }
        match (arity(a.signature(), a.name()), arity(b.signature(), b.name())) { (Some(x), Some(y)) => if exactly { x == y && gives_same(a.signature(), a.name(), b.signature(), b.name()) } else { y <= x || b.signature().contains("...") || a.signature().contains("...") }, _ => true }
    }
    fn having(&self, i: usize, m: usize) -> &[usize] { self.with.get(&(self.g.at(i).lang(), self.g.at(m).name())).map_or(&[], |v| v) }
    fn matches(&self) -> Vec<(usize, Fit)> { self.asked.par_iter().map(|(i, want)| (*i, self.fit(*i, want))).collect() }
    fn fit(&self, i: usize, want: &[usize]) -> Fit {
        let mut fit = Fit::default();
        let needed: Vec<usize> = want.iter().copied().filter(|m| !self.is_optional(*m)).collect();
        // The value of each member of an object that is wanted.
        let values = |v: &[(&str, usize)]| -> Vec<(usize, usize)> { want.iter().filter_map(|m| Some((*m, v.iter().find(|x| x.0 == self.g.at(*m).name())?.1))).collect() };
        // Where nothing is required, what has one of them will do.
        if needed.is_empty() {
            let some: FxHashSet<usize> = want.iter().flat_map(|m| self.having(i, *m)).copied().collect();
            for v in some.iter().filter_map(|k| self.objects.get(k)) { let hit = values(v); if hit.iter().all(|(m, o)| self.fits(*m, *o)) { fit.objects.extend(hit); } }
            return fit;
        }
        let mut all: Vec<&[usize]> = needed.iter().map(|m| self.having(i, *m)).collect();
        all.sort_by_key(|v| v.len());
        let Some((few, rest)) = all.split_first() else { return fit };
        for k in few.iter().filter(|k| rest.iter().all(|v| v.binary_search(k).is_ok())) {
            if let Some(v) = self.objects.get(k) {
                let hit = values(v);
                if needed.iter().all(|m| hit.iter().any(|(x, o)| x == m && self.fits(*m, *o))) { fit.objects.extend(hit); }
                continue;
            }
            if !self.h.by_methods(i) && self.h.under.contains_key(&i) { continue; }
            let has = self.h.all(*k);
            if needed.iter().all(|m| has.iter().any(|h| self.h.same_name(*h, *m) && self.fits(*m, *h))) { fit.types.push((*k, has)); }
        }
        fit
    }
    /// The types that fit, each with whether that is certain: only with
    /// method sets, if the types of all methods are known to be the same.
    fn certain(&self, found: &[(usize, Fit)]) -> Vec<(u32, u32, bool)> {
        // `type List[T any]` has type parameters, `type Bytes []byte` has none.
        let generic = |i: usize| { let n = self.g.at(i); n.signature().split_once(n.name()).is_some_and(|x| x.1.starts_with('[')) };
        // What an interface takes over from outside is not known.
        let whole = |i: usize| self.h.by_methods(i) && !generic(i) && self.h.embeds_known(i);
        let mut out: Vec<(u32, u32, bool)> = found.par_iter().flat_map_iter(|(i, fit)| {
            let firm = self.h.supertypes(*i).into_iter().all(whole);
            let sure = |m: &usize, has: &[usize]| has.iter().any(|h| self.h.same_name(*h, *m) && self.same_type(*m, *h) == Some(true));
            fit.types.iter().map(|(k, has)| (*k as u32, *i as u32, firm && !generic(*k) && self.asked[i].iter().all(|m| sure(m, has)))).collect::<Vec<_>>()
        }).collect();
        out.sort_unstable();
        out
    }
}
/// See `Structural::objects`; `names` are asked for by some type.
fn objects<'g>(h: &Hierarchy<'g>, names: &FxHashSet<(&str, &str)>) -> FxHashMap<usize, Vec<(&'g str, usize)>> {
    let g = h.g;
    let mut out: FxHashMap<usize, Vec<(&str, usize)>> = FxHashMap::default();
    for (f, o) in &h.held { out.entry(*o as usize).or_default().push((g.at(*f as usize).name(), *f as usize)); }
    let properties: Vec<usize> = h.symbols.par_iter().filter(|x| x.1 == SymbolKind::Property).map(|x| x.0).filter(|p| { let n = g.at(*p); names.contains(&(n.lang(), n.name())) }).collect();
    for p in &properties {
        let n = g.at(*p);
        let Some(o) = holder_of(g, *p).filter(|o| g.at(*o).kind == NodeKind::Symbol && !kind(g, *o).is_type()) else { continue };
        if let Some((_, f)) = g.out(o).chain(g.out(*p)).find(|(e, f)| e.kind == EdgeKind::References && e.path() == n.path() && e.end == n.end && e.start >= n.start && kind(g, *f).is_callable()) { out.entry(o).or_default().push((n.name(), f)); }
    }
    // What it holds besides.
    for p in properties { if let Some(v) = holder_of(g, p).and_then(|o| out.get_mut(&o)) && !v.iter().any(|x| x.0 == g.at(p).name()) { v.push((g.at(p).name(), p)); } }
    out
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

    /// Types that embed something from outside the project: which methods
    /// they have from there is not known.
    pub fn open(&self) -> &[u32] { &self.open }

    /// `semantics` gives the rules of a language by its name.
    pub fn new(g: &CodeGraph, semantics: &dyn Fn(&str) -> &'static Semantics) -> Dispatch {
        let mut h = Hierarchy::declared(g, semantics);
        let structural = Structural::new(&h);
        let found = structural.matches();
        let fits = structural.certain(&found);
        let mut below: Vec<(u32, u32)> = vec![];
        for (i, fit) in found {
            below.extend(fit.objects.into_iter().filter(|(m, o)| m != o && kind(g, *o).is_callable()).map(|(m, o)| (m as u32, o as u32)));
            if !fit.types.is_empty() { h.under.entry(i).or_default().extend(fit.types.into_iter().map(|(k, has)| (k, Some(has)))); }
        }
        below.par_extend(h.under.par_iter().flat_map_iter(|(top, _)| h.below(*top)));
        // `const w: Wire = { send() {} }`: the type stands with the holder.
        for (f, o) in &h.held {
            for (_, ty) in g.out(*o as usize).filter(|(e, _)| e.kind == EdgeKind::HasType) { below.extend(h.all(ty).into_iter().filter(|m| h.replaces(*f as usize, *m)).map(|m| (m as u32, *f))); }
        }
        let open = h.types.iter().filter(|i| h.by_methods(**i) && kind(g, **i) == SymbolKind::Struct && !h.embeds_known(**i)).map(|i| *i as u32).collect();
        let turned = |v: &[(u32, u32)]| v.iter().map(|(a, b)| (*b, *a)).collect();
        Dispatch { above: Pairs::new(turned(&below)), below: Pairs::new(below), holds: Pairs::new(turned(&h.held)), held: Pairs::new(h.held), fits, open }
    }
}
