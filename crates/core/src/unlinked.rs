//! Uses that could not be linked to anything, for example because they import
//! from build output that is not there. Dropping them would make it look
//! certain that nobody calls a function, so each may mean any of that name.

use crate::around::{Around, callable};
use aperture_model::*;
use aperture_module_api::*;
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};

/// A use from a thing of a name, which may be that of a member or of anything
/// else; `kind` is none if it was only imported by that name.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Use { from: u32, name: u32, member: bool, other: bool, kind: Option<u8>, /// Where the name begins.
    at: u32 }
pub struct Unlinked { uses: Vec<Use>, /// Names, and the symbols that have them.
    named: Vec<(u32, u32)>, names: u32,
    /// What each file only names to export it again.
    offers: FxHashMap<u32, Vec<Span>>,
    /// Types and implementation blocks with a supertype from outside.
    pub foreign: Vec<u32> }

fn member(g: &CodeGraph, i: u32) -> bool { SymbolKind::parse(g.at(i as usize).sub()).is_some_and(|k| k.is_member()) }

/// What a name in the code may stand for: a member, or anything else.
type Fits = (bool, bool);
/// What all files need to know.
struct Project<'a> { g: &'a CodeGraph, view: &'a dyn FactsView, around: &'a Around, /// By language and name.
    names: FxHashMap<(&'a str, &'a str), u32>, /// Packages of others.
    foreign: FxHashSet<&'a str> }
/// One file, and which of its uses are linked.
struct File<'a> { of: &'a Project<'a>, i: u32, path: &'a str, lang: &'a str, rules: &'static Semantics, facts: &'a FileFacts, /// By where the name begins.
    done: FxHashSet<u32>, /// It imports all that some module has.
    star: bool, /// Imports that lead to packages of others, and to nothing here.
    gone: FxHashSet<u32> }
#[derive(Default)]
struct Told { uses: Vec<Use>, offers: Option<(u32, Vec<Span>)>, foreign: Vec<u32> }

fn is_word(c: char) -> bool { c.is_alphanumeric() || matches!(c, '_' | '$') }
/// Names of packages in use that are none of this project.
fn foreign<'a>(g: &'a CodeGraph, view: &dyn FactsView) -> FxHashSet<&'a str> {
    // What a project offers itself under the name of a package may be
    // missing only because it was not built.
    let ours: Vec<String> = view.packages().into_iter().map(|p| p.name).filter(|n| !n.is_empty()).collect();
    // `lib/dist/format` where there is a directory `lib`.
    let tops: FxHashSet<&str> = g.files().filter_map(|(_, n)| Some(n.path().split_once('/')?.0)).collect();
    let own = |n: &str| tops.contains(n.split(['/', '.', ':']).next().unwrap_or(n)) || ours.iter().any(|o| n.strip_prefix(o.as_str()).is_some_and(|r| r.is_empty() || r.starts_with(['/', '.', ':'])));
    g.nodes().filter(|(_, n)| n.kind == NodeKind::Package && !own(n.name())).map(|(_, n)| n.name()).collect()
}

impl<'a> Project<'a> {
    fn read(&self, i: u32, path: &str, lang: &str) -> Option<Told> {
        let facts = self.view.facts(path)?;
        let (mut away, mut here): (FxHashSet<u32>, FxHashSet<u32>) = Default::default();
        for (e, j) in self.g.out(i as usize).filter(|(e, _)| e.kind == EdgeKind::Imports) { if self.g.at(j).kind == NodeKind::Package && self.foreign.contains(self.g.at(j).name()) { away.insert(e.start); } else { here.insert(e.start); } }
        let file = File {
            of: self, i, path, lang, rules: self.view.semantics(lang), facts: &facts,
            done: self.g.written_in(path).filter(|e| e.best()).map(|e| e.start).collect(),
            star: facts.imports.iter().any(|m| m.names.iter().any(|n| n.name == "*" && n.alias.is_empty())),
            gone: away.difference(&here).copied().collect(),
        };
        let offers: Vec<Span> = facts.imports.iter().filter(|m| m.exported).map(|m| m.span).collect();
        Some(Told { uses: file.uses(), offers: (!offers.is_empty()).then_some((i, offers)), foreign: file.foreign() })
    }
}
impl File<'_> {
    fn is_gone(&self, m: &ImportFact) -> bool { self.gone.contains(&m.span.start) }
    fn imports(&self, x: &str) -> bool { self.facts.imports.iter().any(|m| m.names.iter().any(|n| n.alias == x)) }
    /// `errors.New` is none of ours if `errors` is a package of others.
    /// What is worked out from something of ours may be.
    fn outside(&self, q: &str) -> bool {
        if q.contains(['[', '@', '=']) { return false; }
        let first = q.split(|c| !is_word(c)).next().unwrap_or("");
        let mut of = self.facts.imports.iter().filter(|m| m.names.iter().any(|n| n.alias == first)).peekable();
        if of.peek().is_none() { return self.rules.separator == "::" && q.starts_with(&format!("{first}::")) && self.of.foreign.contains(first); }
        of.all(|m| self.is_gone(m))
    }
    /// `b` in `a.b` is a member of something, unless `a` was imported and may
    /// be a module; and in `Promise.b` of nothing here.
    fn fits(&self, qualifier: Option<&str>) -> Fits {
        let Some(q) = qualifier else { return (false, true) };
        if self.outside(q) { return (false, false); }
        if q.contains("::") { return (true, true); }
        // `Cart` of `Cart.total`, `:Cart` or `Cart()[]`.
        let first = q.trim_start_matches([':', '\'']).split(|c| !(is_word(c) || c == '?')).next().unwrap_or(q);
        (matches!(first, "" | "?" | "this") || self.rules.is_receiver(first) || self.rules.parent.contains(&first) || self.star || self.imports(first) || self.of.names.contains_key(&(self.lang, first)), q == "?" || self.star || self.imports(q))
    }
    fn uses(&self) -> Vec<Use> {
        let f = self.facts;
        let mut uses = vec![];
        let mut may = |name: &str, at: Span, fits: &dyn Fn() -> Fits, kind| if !self.done.contains(&at.start) && let Some(name) = self.of.names.get(&(self.lang, name)) {
            let (member, other) = fits();
            if member || other { uses.push(Use { from: self.of.around.of(self.path, at).unwrap_or(self.i), name: *name, member, other, kind, at: at.start }); }
        };
        for r in &f.refs {
            // `render()`, which was imported from a package.
            if r.qualifier == NONE && self.outside(f.name(r.name)) { continue; }
            may(f.name(r.name), r.span, &|| self.fits((r.qualifier != NONE).then(|| f.name(r.qualifier))), Some(r.kind as u8));
        }
        // It may go by another name here.
        for (a, b, x) in &f.import_sites { if let Some(m) = f.imports.get(*a as usize) && let Some(n) = m.names.get(*b as usize) && n.alias != n.name && !self.is_gone(m) { may(&n.name, *x, &|| (true, true), None); } }
        uses.sort_unstable();
        uses.dedup();
        uses
    }
    /// See `Unlinked::foreign`.
    fn foreign(&self) -> Vec<u32> {
        let (f, g) = (self.facts, self.of.g);
        let inert = self.of.view.vocabulary(self.path).map_or(&[][..], |v| v.inert);
        f.refs.iter().filter(|r| matches!(r.kind, RefKind::Extends | RefKind::Implements) && r.in_def != NONE && !self.done.contains(&r.span.start) && !inert.contains(&f.name(r.name)))
            .filter_map(|r| { let d = f.defs.get(r.in_def as usize)?; g.in_file(self.path).find(|(_, n)| n.kind == NodeKind::Symbol && n.start == d.span.start && n.end == d.span.end).map(|n| n.0 as u32) }).collect()
    }
}

impl Unlinked {
    pub fn new(g: &CodeGraph, view: &dyn FactsView, around: &Around) -> Unlinked {
        let mut names: FxHashMap<(&str, &str), u32> = FxHashMap::default();
        let mut named: Vec<(u32, u32)> = g.symbols().map(|(i, n)| { let next = names.len() as u32; (*names.entry((n.lang(), n.name())).or_insert(next), i as u32) }).collect();
        let count = names.len() as u32;
        let files: Vec<(u32, &str, &str)> = g.files().map(|(i, n)| (i as u32, n.path(), n.lang())).collect();
        let project = Project { g, view, around, names, foreign: foreign(g, view) };
        let told: Vec<Told> = files.par_iter().with_max_len(16).filter_map(|(i, path, lang)| project.read(*i, path, lang)).collect();
        let mut used = vec![false; count as usize];
        let (mut uses, mut offers) = (Vec::with_capacity(told.iter().map(|t| t.uses.len()).sum()), FxHashMap::default());
        let mut foreign = vec![];
        for t in told { foreign.extend(t.foreign); for u in &t.uses { used[u.name as usize] = true; } uses.extend(t.uses); offers.extend(t.offers); }
        named.retain(|n| used[n.0 as usize]);
        foreign.sort_unstable();
        foreign.dedup();
        Unlinked { uses, named, names: count, offers, foreign }
    }
    /// The same without what is guessed from a name alone.
    pub fn without_names(&self) -> Unlinked { Unlinked { uses: vec![], named: vec![], names: 0, offers: self.offers.clone(), foreign: self.foreign.clone() } }
    /// Methods that code outside of the project may call, each with the type
    /// or the file that offers it: those of a type with a foreign supertype,
    /// those that a framework or the language itself runs by name.
    pub fn open(&self, g: &CodeGraph, view: &dyn FactsView, around: &Around) -> Vec<(u32, u32)> {
        let methods = |t: usize| g.out(t).filter(|(e, m)| e.kind == EdgeKind::Contains && callable(&g.at(*m))).map(|x| x.1);
        let mut out: Vec<(u32, u32)> = self.foreign.iter().flat_map(|t| methods(*t as usize).filter(|m| g.at(*t as usize).sub() == "impl" || g.at(*m).exported).map(move |m| (*t, m as u32))).collect();
        let fits = |names: &[&str], n: &str| names.iter().any(|x| x.split_once('*').map_or(*x == n, |(a, b)| n.len() > a.len() + b.len() && n.starts_with(a) && n.ends_with(b)));
        out.par_extend((0..g.len()).into_par_iter().filter(|i| g.is(*i)).filter_map(|i| {
            let n = g.at(i);
            if !callable(&n) { return None; }
            let named = SymbolKind::parse(n.sub()) == Some(SymbolKind::Method) && view.vocabulary(n.path()).is_some_and(|v| fits(v.implicit, n.name()));
            (named || n.attrs().contains("\"framework\"")).then(|| Some((around.file(n.path())?, i as u32)))?
        }));
        out
    }
    /// Is it named here only to export it again?
    pub fn passes_on(&self, file: u32, e: &Edge<'_>) -> bool { self.offers.get(&file).is_some_and(|v| v.iter().any(|m| m.start <= e.start && e.end <= m.end)) }
    /// The uses of these kinds, or of any if there are none, that may mean
    /// one of the picked symbols.
    pub fn links(&self, g: &CodeGraph, pick: fn(&Node<'_>) -> bool, kinds: &[RefKind]) -> ByName {
        let out = self.named.par_iter().filter_map(|(name, i)| { let n = g.at(*i as usize); pick(&n).then(|| (name * 2 + member(g, *i) as u32, *i)) }).collect();
        let into = self.uses.iter().filter(|u| kinds.is_empty() || u.kind.is_none_or(|k| kinds.iter().any(|x| *x as u8 == k)))
            .flat_map(|u| [u.other.then_some((u.from, u.name * 2)), u.member.then_some((u.from, u.name * 2 + 1))]).flatten().collect();
        ByName { names: self.names * 2, into, out }
    }
    /// The same for each place where one of these uses is written: by the thing
    /// it is in and where it begins.
    pub fn places(&self, g: &CodeGraph, pick: fn(&Node<'_>) -> bool, kinds: &[RefKind]) -> (Vec<(u32, u32, u32)>, Vec<(u32, u32)>) {
        let into = self.uses.iter().filter(|u| u.kind.is_some_and(|k| kinds.iter().any(|x| *x as u8 == k)))
            .flat_map(|u| [u.other.then_some((u.from, u.at, u.name * 2)), u.member.then_some((u.from, u.at, u.name * 2 + 1))]).flatten().collect();
        (into, self.links(g, pick, kinds).out)
    }
    /// Symbols that some use may mean which was not linked to anything.
    pub fn doubted(&self, g: &CodeGraph) -> FxHashSet<u32> {
        let used: FxHashSet<(u32, bool)> = self.uses.iter().flat_map(|u| [u.other.then_some((u.name, false)), u.member.then_some((u.name, true))]).flatten().collect();
        self.named.iter().filter(|(name, i)| used.contains(&(*name, member(g, *i)))).map(|x| x.1).collect()
    }
}
/// Who uses a name, and which symbols have it: any of the first may mean any
/// of the second.
pub struct ByName { pub names: u32, pub into: Vec<(u32, u32)>, pub out: Vec<(u32, u32)> }
