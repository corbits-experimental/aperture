//! What packages offered before a change and offer after it, name by name.
//! Where a name leads may move from file to file; that changes nothing for
//! whoever asks for the name.

use crate::parameters::{self, Difference, Parameter};
use crate::{Abilities, past, surface, trust};
use aperture_model::*;
use aperture_module_api::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::BTreeSet;
use std::sync::Arc;

/// Something under a name that others may use.
#[derive(Clone, Debug, Default)]
pub struct Offer {
    pub package: Arc<str>,
    /// Never published, so all who use it are in this project.
    pub private: bool,
    pub entry: Arc<str>,
    pub name: String,
    pub kind: String,
    /// As it is written, without the words that say who may reach it.
    pub signature: String,
    /// The same with one spelling for each type, to compare it.
    plain: String,
    pub path: Arc<str>,
    pub qname: String,
    pub line: u32,
    /// Of a function in one of the files that were asked for.
    pub parameters: Option<Vec<Parameter>>,
    /// Its number in the graph of its version.
    symbol: u32,
}
impl Offer {
    /// How others write it: the package, what is entered, and the name there.
    pub fn full(&self) -> String { [&*self.package, &*self.entry, &self.name].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("/") }
}
type Key = (Arc<str>, Arc<str>, String);
/// All that the packages of one version offer.
#[derive(Default)]
pub struct Offers {
    pub list: Vec<Offer>,
    /// Packages of which nobody can tell where others enter them.
    pub unknown: BTreeSet<String>,
    /// Their directories.
    pub packages: FxHashMap<String, String>,
    at: FxHashMap<Key, Vec<u32>>,
    /// The other names of a module or type, and the one that what is in it is
    /// listed under.
    also: FxHashMap<Key, String>,
}
impl Offers {
    /// Everything under this name, by whichever way it leads there.
    pub fn find(&self, package: &str, entry: &str, name: &str) -> Vec<&Offer> {
        let (package, entry): (Arc<str>, Arc<str>) = (package.into(), entry.into());
        let mut name = name.to_string();
        // Each step replaces the longest beginning that has another name.
        for _ in 0..8 {
            if let Some(v) = self.at.get(&(package.clone(), entry.clone(), name.clone())) { return v.iter().map(|i| &self.list[*i as usize]).collect(); }
            let Some((other, rest)) = name.rmatch_indices('.').find_map(|(i, _)| Some((self.also.get(&(package.clone(), entry.clone(), name[..i].to_string()))?, &name[i..]))) else { return vec![] };
            name = format!("{other}{rest}");
        }
        vec![]
    }
    /// Those of the project as `cx` sees it, with the parameters of functions
    /// in `detailed` files.
    pub fn of(cx: &AnalysisContext, detailed: &BTreeSet<String>) -> Result<Offers> {
        let (g, s) = (cx.graph()?, cx.surface()?);
        let mut out = Offers::default();
        for p in &s.packages { if p.entries.is_none() { out.unknown.insert(p.name.clone()); } out.packages.insert(p.name.clone(), p.dir.clone()); }
        let names: Vec<Arc<str>> = s.packages.iter().map(|p| p.name.as_str().into()).collect();
        let mut entries: FxHashMap<&str, Arc<str>> = FxHashMap::default();
        let mut paths: FxHashMap<&str, Arc<str>> = FxHashMap::default();
        let mut all: Vec<(usize, &[surface::Name])> = s.all().collect();
        all.sort_unstable_by_key(|x| x.0);
        for (i, ways) in all {
            let n = g.at(i);
            let base = Offer { path: paths.entry(n.path()).or_insert_with(|| n.path().into()).clone(), ..offer(cx, &g, i, detailed.contains(n.path())) };
            let mut first: FxHashMap<(u32, &str), &str> = FxHashMap::default();
            for w in ways {
                let (package, entry) = (names[w.package as usize].clone(), entries.entry(&w.entry).or_insert_with(|| w.entry.as_str().into()).clone());
                if let Some(f) = first.get(&(w.package, w.entry.as_str())) { out.also.insert((package.clone(), entry.clone(), w.name.clone()), f.to_string()); } else { first.insert((w.package, &w.entry), &w.name); }
                out.at.entry((package.clone(), entry.clone(), w.name.clone())).or_default().push(out.list.len() as u32);
out.list.push(Offer { package, private: s.packages[w.package as usize].private, entry, name: w.name.clone(), ..base.clone() });
            }
        }
        // Files under a name.
        let mut first: FxHashMap<(u32, u32, &str), &str> = FxHashMap::default();
        for (at, w) in &s.modules {
            let key = (names[w.package as usize].clone(), entries.entry(&w.entry).or_insert_with(|| w.entry.as_str().into()).clone(), w.name.clone());
            if let Some(f) = first.get(&(*at, w.package, w.entry.as_str())) { out.also.insert(key.clone(), f.to_string()); } else { first.insert((*at, w.package, &w.entry), &w.name); }
            if out.at.contains_key(&key) { continue; }
            let n = g.at(*at as usize);
            out.at.insert(key.clone(), vec![out.list.len() as u32]);
            out.list.push(Offer { private: s.packages[w.package as usize].private, package: key.0, entry: key.1, name: key.2, kind: "module".into(), path: n.path().into(), line: n.line, symbol: *at, ..Default::default() });
        }
        Ok(out)
    }
}
/// A symbol by itself, with its parameters if asked for.
fn offer(cx: &AnalysisContext, g: &CodeGraph, i: usize, detailed: bool) -> Offer {
    let n = g.at(i);
    let words = cx.files.language(n.path()).map_or(&[][..], |l| cx.files.semantics(l).visibility);
    let mut signature = n.signature();
    while let Some((w, rest)) = signature.split_once(' ') && words.contains(&w) { signature = rest; }
    // The value of a constant is not what it is to others.
    if matches!(SymbolKind::parse(n.sub()), Some(SymbolKind::Constant | SymbolKind::Variable | SymbolKind::Property | SymbolKind::Field)) { signature = signature.split_once(" = ").map_or(signature, |x| x.0); }
    let spelled = |s: &str| cx.files.language(n.path()).map_or(&[][..], |l| cx.files.semantics(l).spellings).iter().fold(s.to_string(), |s, (a, b)| s.replace(a, b));
    let detailed = detailed && SymbolKind::parse(n.sub()).is_some_and(|k| k.is_callable());
    Offer { name: n.qname().into(), kind: n.sub().into(), signature: signature.into(), plain: spelled(signature), path: n.path().into(), qname: n.qname().into(), line: n.line, symbol: i as u32,
        parameters: if detailed { cx.files.source(n.path()).and_then(|src| parameters::of(cx.files, n.path(), &src, named_at(cx, &n)?)).map(|mut v| { for p in &mut v { p.is = spelled(&p.is); } v }) } else { None }, ..Default::default() }
}
/// Where the name of a definition stands.
fn named_at(cx: &AnalysisContext, n: &Node<'_>) -> Option<u32> { cx.files.facts(n.path())?.defs.iter().find(|d| d.span.start == n.start && d.span.end == n.end && d.name == n.name()).map(|d| d.name_span.start) }

/// A use, by where it is written.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Site { pub path: String, pub line: u32, start: u32 }
/// Certain uses of a symbol outside these files.
fn left(g: &CodeGraph, i: usize, changed: &BTreeSet<String>) -> Vec<Site> {
    let mut v: Vec<Site> = g.inc(i).filter(|(e, _)| e.kind.is_use() && trust(e.confidence()) >= trust(Confidence::Scoped) && !changed.contains(e.path())).map(|(e, _)| Site { path: e.path().into(), line: e.line, start: e.start }).collect();
    v.sort();
    v.dedup();
    v
}

/// What is no longer as it was for those who use it.
#[derive(Clone, Debug)]
pub struct Altered {
    /// Under each of the names that this is about; under one without a package
    /// if only its file exports it.
    pub before: Vec<Offer>,
    /// `None` if the name is gone.
    pub after: Option<Offer>,
    /// Where the same code is now, if the name that is gone was its own.
    pub now: Option<Offer>,
    /// Empty if there are no parameters to compare, or if they are the same.
    pub parameters: Vec<Difference>,
    /// Certain uses outside the change; where the name is gone, those that
    /// lead nowhere now.
    pub left: Vec<Site>,
    /// Something may still provide the name that is gone: a supertype outside
    /// this project, or a function that is asked for any name.
    pub open: bool,
}
/// A package, or a way into one, that offers nothing any more.
#[derive(Clone, Debug)]
pub struct Closed {
    /// One of the names there.
    pub example: Offer,
    pub names: usize,
    /// What the package in its place is called now.
    pub now: Option<String>,
}
#[derive(Default)]
pub struct Comparison {
    pub altered: Vec<Altered>,
    pub closed: Vec<Closed>,
    /// Packages of which nobody can tell where others enter them.
    pub unknown: BTreeSet<String>,
    /// Is there a package of which that can be told?
    pub known: bool,
}

/// What a file says that others may see. If none of it is lost, neither is
/// any name. Where the files of a package share their names, the other files
/// see every function.
fn shown(f: &FileFacts, shared: bool) -> BTreeSet<String> {
    let of = |i: usize, d: &DefFact| format!("{} {} {} {} {}", d.kind.as_str(), f.qualified_name(i), d.exported, d.public, d.signature);
    f.defs.iter().enumerate().filter(|(_, d)| d.exported || d.public || d.kind == SymbolKind::Module || shared && d.kind.is_callable()).map(|(i, d)| of(i, d))
        .chain(f.imports.iter().map(|m| format!("{} {} {} {:?}", m.specifier, m.exported, m.public, m.names.iter().map(|n| (&n.name, &n.alias)).collect::<Vec<_>>())))
        .chain(f.offers.iter().flatten().map(|n| format!("offers {n}"))).chain(f.offers.is_some().then(|| "offers".to_string())).collect()
}
fn may_lose(cx: &AnalysisContext, c: &Change) -> Result<bool> {
    for f in &c.all.files {
        let old = f.old_path.as_deref().unwrap_or(&f.path);
        // Packages say of themselves what they offer.
        if cx.files.language(old).is_none() { if past::decides(cx, old) && !old.ends_with("-lock.json") { return Ok(true); } continue; }
        let Some(was) = f.old_blob else { continue };
        let Some(is) = f.new_blob.filter(|_| old == f.path) else { return Ok(true) };
        let v = cx.files.historical(&f.path, &[was, is])?;
        let [Some(a), Some(b)] = &v[..] else { return Ok(true) };
        let shared = cx.files.language(old).is_some_and(|l| cx.files.semantics(l).shared);
        if !shown(a, shared).is_subset(&shown(b, shared)) { return Ok(true); }
    }
    Ok(false)
}

/// Is it the same to its users? They do not see how a parameter is taken apart.
fn same(a: &Offer, b: &Offer) -> bool {
    if a.plain == b.plain { return true; }
    let (Some(p), Some(q)) = (&a.parameters, &b.parameters) else { return false };
    let around = |s: &str| -> String {
        let (mut depth, mut out) = (0i32, String::new());
        for c in s.chars() { match c { '(' => depth += 1, ')' => depth -= 1, _ if depth == 0 => out.push(c), _ => {} } }
        out
    };
    parameters::compare(p, q).is_empty() && around(&a.plain) == around(&b.plain)
}

type Place = (String, String);
/// A symbol that changed for those who use it: where it was, and where it is.
struct Moved { from: Place, to: Option<Place>, /// A type and a value may share a name.
    kind: String }
struct Task { changed: BTreeSet<String>, moved: Vec<Moved> }
/// What has to be known of the old version, so that the new one can be held
/// against it.
struct Before {
    offers: Offers, inner: FxHashMap<Place, Offer>, left: FxHashMap<Place, Vec<Site>>,
    /// Members that called what they replaced, so a supertype has them too.
    replaced: FxHashSet<Place>,
}

/// What a member that is gone from its type leads to now.
enum Inherited { No, From(usize), /// From a supertype outside this project, for certain or perhaps.
    Outside(bool) }
/// What the types of a version take from their supertypes.
struct Heirs<'a> { g: &'a CodeGraph, foreign: &'a [u32] }
impl Heirs<'_> {
    fn member(&self, t: usize, name: &str) -> Option<usize> {
        self.g.out(t).find(|(e, m)| e.kind == EdgeKind::Contains && self.g.at(*m).name() == name).map(|x| x.1)
    }
    /// `t` is the type that had the member.
    fn of(&self, t: usize, name: &str, replaced: bool) -> Inherited {
        let (mut at, mut seen, mut outside) = (vec![t], FxHashSet::from_iter([t]), false);
        while !at.is_empty() {
            let mut next = vec![];
            for t in at {
                if let Some(m) = self.member(t, name) { return Inherited::From(m); }
                outside |= self.foreign.binary_search(&(t as u32)).is_ok();
                for (_, k) in self.g.out(t).filter(|(e, _)| matches!(e.kind, EdgeKind::Extends | EdgeKind::Implements)) {
                    if self.g.at(k).kind != NodeKind::Symbol { outside = true; } else if seen.insert(k) { next.push(k); }
                }
            }
            at = next;
        }
        if outside { Inherited::Outside(replaced) } else { Inherited::No }
    }
}

/// What the change under review takes from those who use the packages of this
/// project, and what the rest of the project still expects.
pub fn compare(cx: &AnalysisContext) -> Result<Comparison> {
    let c = cx.change()?;
    if !may_lose(cx, &c)? {
        let s = cx.surface()?;
        return Ok(Comparison { known: s.packages.iter().any(|p| p.entries.is_some()), unknown: s.packages.iter().filter(|p| p.entries.is_none()).map(|p| p.name.clone()).collect(), ..Default::default() });
    }
    let mut twice = FxHashSet::default();
    let shared = |s: &SymbolChange| SymbolKind::parse(&s.kind).is_some_and(|k| k.is_callable()) && cx.files.language(&s.path).is_some_and(|l| cx.files.semantics(l).shared);
    let moved = c.all.symbols.iter().filter(|s| s.change != "added" && s.change != "modified" && (s.was_exported || shared(s)) || s.was_exported && s.change == "modified").map(|s| Moved {
        from: (s.old_path.clone().unwrap_or_else(|| s.path.clone()), s.old_name.clone().unwrap_or_else(|| s.name.clone())),
        to: (s.change != "removed").then(|| (s.path.clone(), s.name.clone())), kind: s.kind.clone(),
    }).filter(|m| twice.insert(m.from.clone())).collect();
    let task = Arc::new(Task { changed: c.all.files.iter().flat_map(|f| [Some(f.path.clone()), f.old_path.clone()]).flatten().collect(), moved });
    let t = task.clone();
    let old = past::at(cx, &c.from, move |cx| before(cx, &t))?;
    match &c.to { None => after(cx, &task, old), Some(to) => past::at(cx, to, move |cx| after(cx, &task, old)) }
}
fn folder(path: &str) -> &str { path.rsplit_once('/').map_or("", |x| x.0) }
fn place(n: &Node<'_>) -> Place { (n.path().into(), n.qname().into()) }
fn before(cx: &AnalysisContext, t: &Task) -> Result<Before> {
    let g = cx.graph()?;
    let wanted: FxHashMap<&Place, &str> = t.moved.iter().map(|m| (&m.from, m.kind.as_str())).collect();
    let (mut inner, mut uses): (FxHashMap<Place, Offer>, FxHashMap<Place, Vec<Site>>) = Default::default();
    for (i, n) in t.changed.iter().flat_map(|p| g.in_file(p)).filter(|(_, n)| n.kind == NodeKind::Symbol) {
        let at = place(&n);
        let v = left(&g, i, &t.changed);
        if let Some(kind) = wanted.get(&at) && (!inner.contains_key(&at) || n.sub() == *kind) { inner.insert(at.clone(), offer(cx, &g, i, true)); }
        if !v.is_empty() { uses.entry(at).or_default().extend(v); }
    }
    Ok(Before { offers: Offers::of(cx, &t.changed)?, inner, left: uses, replaced: t.changed.iter().flat_map(|p| replaced(cx, p)).collect() })
}
/// Members in a file that call the one of the same name in a supertype.
fn replaced(cx: &AnalysisContext, path: &str) -> Vec<Place> {
    let (Some(f), Some(l)) = (cx.files.facts(path), cx.files.language(path)) else { return vec![] };
    let parent = cx.files.semantics(l).parent;
    f.refs.iter().filter(|r| r.kind == RefKind::Call && r.qualifier != NONE && r.in_def != NONE).filter_map(|r| {
        let d = f.defs.get(r.in_def as usize)?;
        let first = f.name(r.qualifier).split(|c: char| !(c.is_alphanumeric() || c == '_')).next()?;
        (d.name == f.name(r.name) && parent.contains(&first)).then(|| (path.to_string(), f.qualified_name(r.in_def as usize).to_string()))
    }).collect()
}
fn after(cx: &AnalysisContext, t: &Task, was: Before) -> Result<Comparison> {
    let g = cx.graph()?;
    let is = Offers::of(cx, &t.changed)?;
    let now: FxHashMap<Place, usize> = t.changed.iter().flat_map(|p| g.in_file(p)).filter(|(_, n)| n.kind == NodeKind::Symbol).map(|(i, n)| (place(&n), i)).collect();
    let to: FxHashMap<&Place, Option<usize>> = t.moved.iter().map(|m| (&m.from, m.to.as_ref().and_then(|p| g.in_file(&p.0).find(|(_, n)| n.kind == NodeKind::Symbol && n.qname() == p.1 && n.sub() == m.kind).map(|x| x.0).or_else(|| now.get(p).copied())))).collect();
    // Uses that nothing serves any more.
    let mut served: FxHashMap<String, FxHashSet<u32>> = FxHashMap::default();
    let mut lost = |at: &Place| -> Vec<Site> {
        was.left.get(at).into_iter().flatten().filter(|s| !served.entry(s.path.clone()).or_insert_with(|| g.in_file(&s.path).flat_map(|(i, _)| g.out(i)).filter(|(e, _)| e.kind.is_use()).map(|(e, _)| e.start).collect()).contains(&s.start)).cloned().collect()
    };
    // Members that are gone from a type that is still there.
    let heir = |path: &str, qname: &str| -> Result<Inherited> {
        // Which names such a function knows is only seen when it runs.
        let any = cx.files.language(path).and_then(|l| cx.files.semantics(l).any_name);
        let answers = |of: &str, name: &str| {
            let v: Vec<String> = t.changed.iter().filter(|p| folder(p) == folder(path) && any.is_some_and(|a| now.contains_key(&((*p).clone(), format!("{of}{a}"))))).filter_map(|p| Some(cx.files.source(p)?.to_string())).collect();
            let spelled = |name: &str| v.iter().any(|s| s.contains(&format!("'{name}'")) || s.contains(&format!("\"{name}\"")));
            // If it spells out one of the names that are gone, then all that it knows.
            if spelled(name) { Inherited::Outside(true) } else if v.is_empty() || t.moved.iter().any(|m| m.to.is_none() && spelled(m.from.1.rsplit('.').next().unwrap_or(""))) { Inherited::No } else { Inherited::Outside(false) }
        };
        let Some((of, name)) = qname.rsplit_once('.') else {
            // Under the same name there is now what another project offers.
            let bound = cx.files.facts(path).is_some_and(|f| f.imports.iter().flat_map(|m| &m.names).any(|n| if n.alias.is_empty() { n.name == qname } else { n.alias == qname }));
            return Ok(if bound { Inherited::Outside(true) } else { answers("", qname) });
        };
        if let i @ Inherited::Outside(_) = answers(&format!("{of}."), name) { return Ok(i); }
        let at = (path.to_string(), of.to_string());
        let Some(t) = to.get(&at).copied().flatten().or_else(|| now.get(&at).copied()) else { return Ok(Inherited::No) };
        Ok(Heirs { g: &g, foreign: &cx.unlinked()?.foreign }.of(t, name, was.replaced.contains(&(path.to_string(), qname.to_string()))))
    };
    let mut heirs: FxHashMap<Place, (Inherited, Option<Offer>)> = FxHashMap::default();
    for o in was.offers.list.iter().filter(|o| o.kind != "module" && !was.offers.unknown.contains(&*o.package) && is.find(&o.package, &o.entry, &o.name).is_empty()).chain(t.moved.iter().filter_map(|m| was.inner.get(&m.from).filter(|_| to[&m.from].is_none()))) {
        let at = (o.path.to_string(), o.qname.clone());
        if heirs.contains_key(&at) { continue; }
        let h = heir(&o.path, &o.qname)?;
        let from = if let Inherited::From(m) = h { Some(offer(cx, &g, m, true)) } else { None };
        heirs.insert(at, (h, from));
    }
    let heir_of = |o: &Offer| heirs.get(&(o.path.to_string(), o.qname.clone()));
    let mut out = Comparison { known: was.offers.packages.len() > was.offers.unknown.len() || is.packages.len() > is.unknown.len(), unknown: was.offers.unknown.union(&is.unknown).cloned().collect(), ..Default::default() };
    // Names that are gone, by what is entered, and names that lead elsewhere.
    let mut ways: FxHashMap<(&str, &str), (usize, Vec<&Offer>)> = FxHashMap::default();
    let mut other: Vec<(&Offer, &Offer)> = vec![];
    for o in &was.offers.list {
        if out.unknown.contains(&*o.package) { continue; }
        let way = ways.entry((&o.package, &o.entry)).or_default();
        way.0 += 1;
        let v = is.find(&o.package, &o.entry, &o.name);
        if v.is_empty() {
            match heir_of(o) {
                Some((Inherited::Outside(true), _)) => {}
                Some((_, Some(n))) => if !same(o, n) { other.push((o, n)) },
                _ => way.1.push(o),
            }
            continue;
        }
        if o.kind == "module" || v.iter().any(|n| n.kind == "module" || same(o, n)) { continue; }
        // Of several under one name, the one that is new.
        let had = was.offers.find(&o.package, &o.entry, &o.name);
        let new = |n: &&&Offer| !had.iter().any(|h| h.signature == n.signature);
        other.push((o, v.iter().filter(new).find(|n| n.kind == o.kind).or_else(|| v.iter().find(new)).unwrap_or(&v[0])));
    }
    let mut groups: std::collections::BTreeMap<(Place, bool), (Vec<&Offer>, Option<&Offer>)> = Default::default();
    let at = |o: &Offer| (o.path.to_string(), if o.qname.is_empty() { o.name.clone() } else { o.qname.clone() });
    let mut packages: FxHashMap<&str, (usize, &Offer)> = FxHashMap::default();
    for (all, gone) in ways.into_values() {
        let Some(first) = gone.iter().min_by_key(|o| (&o.path, o.line)) else { continue };
        if !is.packages.contains_key(&*first.package) { let p = packages.entry(&first.package).or_insert((0, first)); (p.0, p.1) = (p.0 + all, if (&first.path, first.line) < (&p.1.path, p.1.line) { first } else { p.1 }); continue; }
        if gone.len() == all && all > 1 && !is.at.keys().any(|k| k.0 == first.package && k.1 == first.entry) { out.closed.push(Closed { example: (*first).clone(), names: all, now: None }); continue; }
        let names: FxHashSet<&str> = gone.iter().map(|o| o.name.as_str()).collect();
        for o in &gone {
            // What it belongs to says it already.
            if o.name.match_indices('.').any(|(i, _)| names.contains(&o.name[..i])) { continue; }
            groups.entry((at(o), true)).or_default().0.push(o);
        }
    }
    out.closed.extend(packages.into_iter().map(|(p, (names, o))| Closed {
        example: Offer { entry: "".into(), ..o.clone() }, names,
        now: is.packages.iter().find(|(n, dir)| was.offers.packages.get(p) == Some(dir) && !was.offers.packages.contains_key(*n)).map(|x| x.0.clone()),
    }));
    out.closed.sort_by_key(|x| x.example.full());
    for (o, n) in other { let g = groups.entry((at(o), false)).or_default(); g.0.push(o); g.1 = Some(n); }
    let offered: FxHashSet<Place> = groups.keys().map(|k| k.0.clone()).collect();
    let differ = |a: &Offer, b: &Offer| match (&a.parameters, &b.parameters) { (Some(a), Some(b)) => parameters::compare(a, b), _ => vec![] };
    for ((from, gone), (mut names, new)) in groups {
        names.sort_by_key(|o| (o.name.len(), o.full()));
        let moved = to.get(&from).copied().flatten();
        out.altered.push(Altered {
            left: if gone { lost(&from) } else { new.map_or(vec![], |n| left(&g, n.symbol as usize, &t.changed)) },
            parameters: new.map_or(vec![], |n| differ(names[0], n)),
            now: moved.filter(|_| gone).map(|i| offer(cx, &g, i, false)),
            open: gone && matches!(heir_of(names[0]), Some((Inherited::Outside(_), _))),
            before: names.into_iter().cloned().collect(), after: new.cloned(),
        });
    }
    // What only its own file exports matters where it is still used.
    let gone: BTreeSet<&Place> = t.moved.iter().filter(|m| m.to.as_ref() != Some(&m.from)).map(|m| &m.from).collect();
    for m in &t.moved {
        let Some(old) = was.inner.get(&m.from).filter(|_| !offered.contains(&m.from)) else { continue };
        let new = to[&m.from];
        let open = match heir_of(old) { Some((Inherited::Outside(true), _)) => continue, Some((Inherited::Outside(false), _)) => true, _ => false };
        let left = if gone.contains(&m.from) { lost(&m.from) } else { new.map_or(vec![], |i| left(&g, i, &t.changed)) };
        if left.is_empty() { continue; }
        let new = new.map(|i| offer(cx, &g, i, true));
        if gone.contains(&m.from) { out.altered.push(Altered { before: vec![old.clone()], after: None, now: new, parameters: vec![], left, open }); }
        else if let Some(n) = new.filter(|n| !same(old, n)) { out.altered.push(Altered { parameters: differ(old, &n), before: vec![old.clone()], after: Some(n), now: None, left, open: false }); }
    }
    Ok(out)
}
