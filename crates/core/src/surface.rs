//! What a package makes public: the names others can reach from where they
//! enter it, however many files pass them on.

use aperture_model::*;
use aperture_module_api::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::Arc;

/// Something under the name that others know it by.
#[derive(Clone, Debug, PartialEq)]
pub struct Name {
    /// By number in `Surface::packages`.
    pub package: u32,
    /// What is asked for to get it: `""` or `testing` of `pkg/testing`.
    pub entry: String,
    pub name: String,
}
#[derive(Default)]
pub struct Surface {
    pub packages: Vec<Package>,
    /// The ways to each symbol, one through each module; members have that of
    /// the first way to what they belong to.
    names: FxHashMap<u32, Vec<Name>>,
    /// Files and modules that a name stands for.
    pub modules: Vec<(u32, Name)>,
}
impl Surface {
    pub fn names(&self, symbol: usize) -> &[Name] { self.names.get(&(symbol as u32)).map_or(&[], |v| v) }
    pub fn all(&self) -> impl Iterator<Item = (usize, &[Name])> { self.names.iter().map(|(i, n)| (*i as usize, n.as_slice())) }
    /// The package a file belongs to: the innermost one of its language.
    pub fn package_of(&self, path: &str, language: &str) -> Option<&Package> {
        self.packages.iter().filter(|p| p.language == language && (p.dir.is_empty() || path.strip_prefix(p.dir.as_str()).is_some_and(|r| r.starts_with('/')))).max_by_key(|p| p.dir.len())
    }
    /// Can other packages reach it? `None` if nobody can tell where they
    /// enter this one.
    pub fn is_public(&self, g: &CodeGraph, files: &dyn FactsView, symbol: usize) -> Option<bool> {
        if self.names.contains_key(&(symbol as u32)) { return Some(true); }
        let n = g.at(symbol);
        if self.package_of(n.path(), files.language(n.path())?).is_some_and(|p| p.entries.is_some()) { return Some(false); }
        // What its own file keeps to itself needs no more to be told.
        let shown = n.public || g.inc(symbol).any(|(e, _)| e.detail() == "import" && e.path() == n.path());
        if shown { None } else { Some(false) }
    }
}

/// What one file, module or enum offers by itself.
#[derive(Default)]
struct Offers {
    names: Vec<(String, To)>,
    /// All that these offer, it offers too.
    all_of: Vec<usize>,
}
#[derive(Clone, Copy)]
enum To { Symbol(usize),
    /// A module under a name, and what is in it.
    Scope(usize) }
/// How names are walked: every place is read once, and entered once from each
/// entry, under the shortest name that leads there. Modules that pass each
/// other on have names without end.
struct Walk<'a> { g: &'a CodeGraph, files: &'a dyn FactsView, facts: FxHashMap<usize, Option<Arc<FileFacts>>>, read: FxHashMap<usize, Arc<Offers>>,
    names: FxHashMap<u32, Vec<Name>>, modules: Vec<(u32, Name)>, package: u32, entry: String, hidden: Option<char>, all_imports: bool }
fn is_member(n: &Node) -> bool { SymbolKind::parse(n.sub()).is_some_and(|k| k.is_member()) }
fn below(g: &CodeGraph, i: usize) -> impl Iterator<Item = usize> + '_ { g.out(i).filter(|(e, j)| e.kind == EdgeKind::Contains && g.at(*j).kind == NodeKind::Symbol).map(|x| x.1) }
impl Walk<'_> {
    fn facts(&mut self, file: usize) -> Option<Arc<FileFacts>> { let (g, files) = (self.g, self.files); self.facts.entry(file).or_insert_with(|| files.facts(g.at(file).path())).clone() }
    fn called(&self, name: &str) -> Name { Name { package: self.package, entry: self.entry.clone(), name: name.into() } }
    fn name(&mut self, i: usize, name: String) {
        let new = self.called(&name);
        let all = self.names.entry(i as u32).or_default();
        if all.contains(&new) { return; }
        all.push(new);
        // What is written inside a function is its own; an object inside a
        // type is part of it.
        if all.len() > 1 || !SymbolKind::parse(self.g.at(i).sub()).is_some_and(|k| k.is_type() || k.is_member() && !k.is_callable()) { return; }
        for m in below(self.g, i).filter(|m| self.g.at(*m).public).collect::<Vec<_>>() { let name = format!("{name}.{}", self.g.at(m).name()); self.name(m, name); }
    }
    /// All that can be reached from a file that others enter.
    fn enter(&mut self, file: usize) {
        let mut seen = FxHashSet::from_iter([file]);
        let mut next = std::collections::VecDeque::from([(file, String::new())]);
        while let Some((at, before)) = next.pop_front() {
            // With all that it passes on whole, however far that comes.
            let (mut whole, mut k) = (vec![at], 0);
            let mut had = FxHashSet::from_iter([at]);
            while k < whole.len() {
                let o = self.offers(whole[k]);
                whole.extend(o.all_of.iter().filter(|j| had.insert(**j)));
                for (name, to) in &o.names {
                    // `export *` leaves the default out.
                    if name == "default" && k > 0 { continue; }
                    let full = format!("{before}{name}");
                    let inside = match *to {
                        To::Symbol(i) => { self.name(i, full.clone()); (self.g.at(i).sub() == "module").then_some(i) }
                        To::Scope(j) => { let m = self.called(&full); self.modules.push((j as u32, m)); Some(j) }
                    };
                    if let Some(j) = inside && seen.insert(j) { next.push_back((j, full + ".")); }
                }
                k += 1;
            }
        }
    }
    fn offers(&mut self, at: usize) -> Arc<Offers> {
        if let Some(o) = self.read.get(&at) { return o.clone(); }
        let o = Arc::new(self.look(at).unwrap_or_default());
        self.read.insert(at, o.clone());
        o
    }
    fn look(&mut self, at: usize) -> Option<Offers> {
        let g = self.g;
        let here = g.at(at);
        let mut out = Offers::default();
        // `use Kind::*` offers what is in the enum.
        if here.kind != NodeKind::File && here.sub() != "module" { out.names = below(g, at).filter(|m| g.at(*m).public).map(|m| (g.at(m).name().to_string(), To::Symbol(m))).collect(); return Some(out); }
        let inner = here.kind != NodeKind::File;
        let file = if inner { g.in_file(here.path()).find(|(_, n)| n.kind == NodeKind::File)?.0 } else { at };
        let x = self.facts(file)?;
        let offered = |name: &str, public: bool, hidden: Option<char>| match &x.offers { Some(all) if !inner => all.iter().any(|a| a == name), _ => public && !hidden.is_some_and(|h| name.starts_with(h)) };
        for i in below(g, at) {
            let n = g.at(i);
            // Methods of a type stand beside it in some languages.
            if n.sub() == "impl" || is_member(&n) && !inner { continue; }
            // A macro belongs to the package, wherever it stands.
            if n.sub() == "macro" || !offered(n.name(), n.public, self.hidden) { continue; }
            // `mod x;` is a definition whose inside is another file.
            out.names.push((if n.signature().starts_with("export default") { "default" } else { n.name() }.into(), To::Symbol(i)));
        }
        // Where each import leads.
        let mut leads: FxHashMap<u32, Vec<(Edge<'_>, usize)>> = FxHashMap::default();
        for (e, j) in g.out(file).filter(|(e, _)| e.kind == EdgeKind::Imports || e.detail() == "import") { leads.entry(e.start).or_default().push((e, j)); }
        for (k, m) in x.imports.iter().enumerate() {
            // `mod x;` is a definition too, and stands in itself.
            let around = m.in_def.and_then(|d| x.defs.get(d as usize));
            let place = if m.mechanism == ImportMechanism::Mod { around.and_then(|d| x.defs.get(d.parent? as usize)) } else { around };
            if match place { Some(d) => !inner || (d.span.start, d.span.end) != (here.start, here.end), None => inner } { continue; }
            if !(m.public || m.exported && (self.all_imports || x.offers.is_some())) { continue; }
            for (p, n) in m.names.iter().enumerate() {
                let star = n.name == "*";
                if !n.alias.is_empty() && !offered(&n.alias, true, self.hidden) { continue; }
                let site = x.import_site(k, p).start;
                let to: Vec<usize> = leads.get(&site).into_iter().flatten().filter(|(e, _)| e.detail() == "import").map(|l| l.1).collect();
                let modules = || leads.get(&m.span.start).into_iter().flatten().filter(|(e, j)| e.kind == EdgeKind::Imports && g.at(*j).kind == NodeKind::File && e.detail().split_once(':').is_some_and(|d| d.1.split(',').any(|x| x == n.name))).map(|l| l.1);
                // One statement may name several places, and all of it is passed on.
                let to: Vec<usize> = if star { to.into_iter().chain(modules()).collect() } else if to.is_empty() { modules().collect() } else { to };
                for j in to {
                    if n.alias.is_empty() { if star || g.at(j).kind == NodeKind::File { out.all_of.push(j); } }
                    else { out.names.push((n.alias.clone(), if star || g.at(j).kind == NodeKind::File { To::Scope(j) } else { To::Symbol(j) })); }
                }
            }
        }
        Some(out)
    }
}

/// Every name that every package makes public.
pub fn surface(g: &CodeGraph, files: &dyn FactsView) -> Surface {
    let packages = files.packages();
    let mut w = Walk { g, files, facts: Default::default(), read: Default::default(), names: Default::default(), modules: vec![], package: 0, entry: String::new(), hidden: None, all_imports: false };
    let at: FxHashMap<&str, usize> = g.files().map(|(i, n)| (n.path(), i)).collect();
    for (k, p) in packages.iter().enumerate() {
        (w.package, w.hidden) = (k as u32, files.semantics(p.language).hidden);
        w.read.clear();
        for e in p.entries.iter().flatten() {
            let Some(f) = at.get(e.file.as_str()) else { continue };
            if w.all_imports != e.all_imports { w.read.clear(); }
            (w.entry, w.all_imports) = (e.name.clone(), e.all_imports);
            w.enter(*f);
        }
    }
    let mut s = Surface { packages, names: Default::default(), modules: std::mem::take(&mut w.modules) };
    // What stands apart from the type it belongs to: `impl` blocks, methods
    // beside their type, fields that a constructor makes.
    let shared: FxHashSet<&str> = s.packages.iter().map(|p| p.language).filter(|l| files.semantics(l).shared).collect();
    let home = |n: &Node<'_>| -> (String, bool) { let own = files.language(n.path()).is_some_and(|l| shared.contains(l)); (if own { n.path().rsplit_once('/').map_or("", |x| x.0).into() } else { n.path().to_string() }, own) };
    let types: FxHashMap<(String, String), u32> = w.names.keys().map(|i| g.at(*i as usize)).filter(|n| SymbolKind::parse(n.sub()).is_some_and(|k| k.is_type())).map(|n| ((home(&n).0, n.qname().to_string()), g.idx(n.id).expect("it is there") as u32)).collect();
    let entered: FxHashSet<&str> = s.packages.iter().filter(|p| shared.contains(p.language)).flat_map(|p| p.entries.iter().flatten()).map(|e| e.file.as_str()).collect();
    let mut more: Vec<(usize, usize)> = vec![];
    for (i, n) in g.symbols() {
        if n.sub() == "impl" {
            let Some(t) = implementer(g, i).filter(|t| w.names.contains_key(&(*t as u32))) else { continue };
            // A trait of this project may itself be kept back.
            let open = g.out(t).filter(|(e, _)| e.kind == EdgeKind::Implements && e.path() == n.path() && n.start <= e.start && e.end <= n.end).all(|(_, j)| w.names.contains_key(&(j as u32)));
            if open { more.extend(below(g, i).filter(|m| g.at(*m).public).map(|m| (t, m))); }
        } else if n.public && is_member(&n) && !w.names.contains_key(&(i as u32)) && let Some((owner, _)) = n.qname().rsplit_once('.') {
            let owner = owner.trim_end_matches(".constructor");
            if g.inc(i).any(|(e, j)| e.kind == EdgeKind::Contains && g.at(j).sub() == "impl") { continue; }
            let (place, beside) = home(&n);
            if beside && !entered.contains(n.path()) { continue; }
            if let Some(t) = types.get(&(place, owner.to_string())) { more.push((*t as usize, i)); }
        } else if n.sub() == "macro" && n.public && let Some(l) = files.language(n.path()) && let Some(p) = s.package_of(n.path(), l).filter(|p| p.entries.as_ref().is_some_and(|e| !e.is_empty())) {
            let package = s.packages.iter().position(|x| x == p).unwrap_or(0) as u32;
            w.names.entry(i as u32).or_default().push(Name { package, entry: String::new(), name: n.name().into() });
        }
    }
    for (t, m) in more { let first = w.names[&(t as u32)][0].clone(); w.names.entry(m as u32).or_insert_with(|| vec![Name { name: format!("{}.{}", first.name, g.at(m).name()), ..first }]); }
    s.names = w.names;
    s
}
/// The type that an `impl` block speaks for.
pub fn implementer(g: &CodeGraph, i: usize) -> Option<usize> {
    let n = g.at(i);
    g.out(i).find(|(e, j)| { let t = g.at(*j); e.kind.is_use() && t.name() == n.name() && SymbolKind::parse(t.sub()).is_some_and(|k| k.is_type()) }).map(|x| x.1)
}
