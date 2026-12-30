//! Links names to definitions using only per-file facts.

use crate::{Engine, facts::{Def, Hold, Import, Outline, said, words}, state::Stamp};
use aperture_model::*;
use aperture_module_api::*;
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::Arc;

pub(crate) struct File {
    pub path: String,
    pub blob: BlobId,
    pub key: Option<u64>,
    pub facts: Option<Arc<Outline>>,
    pub views: Vec<Arc<IndexedFacts>>,
    pub id: NodeId,
    pub ids: Arc<Vec<NodeId>>,
    /// Where each import leads.
    pub targets: Arc<Vec<Vec<ImportTarget>>>,
    pub(super) lang: Option<usize>,
}
pub(crate) const ROUNDS: Limit = Limit::new("reexport_steps", 5, "Files that pass on what others export, one after another, through which an import is followed.").within(1, 1_000).indexed();
pub(crate) const GUESSES: Limit = Limit::new("guessed_methods", 3, "Methods of one name that a call on an unknown object is linked to, as a guess; with more it is linked to none.").within(0, 1_000).indexed();
pub(crate) struct Project {
    /// See `ROUNDS`, `GUESSES` and `types::DEEP`.
    rounds: usize, guesses: usize, pub(super) deep: u8,
    pub files: Vec<File>,
    index: FxHashMap<String, u32>,
    /// Members of types that are defined elsewhere, or not at all:
    /// `(name of the type, member)` → definitions.
    members: FxHashMap<(u64, u64), Vec<(u32, u32)>>,
    /// Members written outside of their type, as in `impl` blocks and Go's
    /// methods.
    owned: FxHashMap<(Kind, u64), Vec<(u32, u32)>>,
    /// The blocks that hold them.
    holders: FxHashMap<Kind, Vec<(u32, u32)>>,
    /// What a type extends or implements.
    bases: FxHashMap<Kind, Vec<Kind>>,
    /// By language.
    pub(super) libraries: Vec<Library>,
    /// Methods by bare name, for receivers of unknown type.
    methods: FxHashMap<u64, Vec<(u32, u32)>>,
    pub monikers: FxHashMap<u64, NodeId>,
    shared: Shared,
    /// What a language lets all files see, by its number: names, and modules
    /// that a file declares for an import to find, `declare module "left"`.
    for_all: FxHashMap<(usize, u64), Vec<(u32, u32)>>,
    /// By language: see `Semantics::sees`.
    sees: Vec<Vec<usize>>,
    modules: FxHashMap<(usize, u64), Vec<(u32, u32)>>,
    /// Tells this project from others once all tables are complete.
    ready: u64,
    resolvers: Vec<Arc<dyn ImportResolver>>,
    /// The rules of each language, by its number.
    semantics: Vec<&'static Semantics>,
    root: std::path::PathBuf,
    paths: Vec<String>,
    pub configs: Vec<String>,
    /// What each `ImportTarget::Within` leads to.
    within: FxHashMap<(u32, Vec<String>), Vec<Found>>,
    /// Definitions that stand in for something outside of the project, which
    /// other builds use instead.
    stand_ins: FxHashSet<(u32, u32)>,
    /// The file that says `mod x;` of another.
    declared: FxHashMap<u32, u32>,
    /// Traits that anything has: `impl<T> Show for T`.
    blanket: Vec<Kind>,
    /// Answers of `export`, by file and name.
    memo: Vec<std::sync::Mutex<FxHashMap<(u32, u64), Vec<Found>>>>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Found { Def(u32, u32), Module(u32) }

struct View<'a> { facts: &'a [Option<Arc<Outline>>], index: &'a FxHashMap<String, u32>, root: &'a std::path::Path, paths: &'a [String], read: std::sync::Mutex<std::collections::BTreeSet<String>> }
impl ProjectView for View<'_> {
    fn exists(&self, p: &str) -> bool { self.index.contains_key(p) }
    fn read(&self, p: &str) -> Option<String> {
        if !self.exists(p) { return None; }
        self.read.lock().unwrap().insert(p.into());
        std::fs::read_to_string(self.root.join(p)).ok()
    }
    fn paths(&self) -> &[String] { self.paths }
    fn imports(&self, p: &str) -> Vec<ImportFact> { self.index.get(p).and_then(|i| self.facts.get(*i as usize)?.as_ref()).map_or(vec![], |f| f.imports().map(|i| i.fact()).collect()) }
}

pub(crate) fn file_id(path: &str) -> NodeId { NodeId::of(&["file", path]) }
fn h(s: &str) -> u64 { stable_hash(s.as_bytes()) }
/// A name as a key, apart for those who see only what is open to them.
fn asked(name: &str, open: bool) -> u64 { h(name) ^ open as u64 }

impl File {
    /// Where a module is a file, a precise index defines it over the whole
    /// text. That is the file again, not one more thing in it.
    pub fn is_whole(&self, v: &IndexedFacts, o: &IndexedOccurrence) -> bool {
        o.is_definition && o.span.start == 0 && self.facts.as_ref().is_some_and(|x| o.span.end + 1 >= x.bytes())
            && v.symbols.iter().any(|s| s.moniker == o.moniker && s.kind == SymbolKind::Module)
    }
}
/// Stable ids: overloads are told apart by parameters, and by position only
/// when those are equal too.
pub(crate) fn symbol_ids(path: &str, f: &Outline) -> Vec<NodeId> {
    let q: Vec<String> = (0..f.len() as u32).map(|i| f.qualified_name(i)).collect();
    let mut count: FxHashMap<(&str, SymbolKind), u32> = FxHashMap::default();
    for (i, n) in q.iter().enumerate() { *count.entry((n, f.def(i as u32).kind)).or_default() += 1; }
    let mut used: FxHashMap<(&str, SymbolKind, u32), u32> = FxHashMap::default();
    let id = NodeId::starting(&["symbol", path]);
    q.iter().enumerate().map(|(i, n)| {
        let d = f.def(i as u32);
        if count[&(n.as_str(), d.kind)] > 1 {
            let k = used.entry((n, d.kind, d.params_hash)).or_default();
            let extra = format!("{:x}.{k}", d.params_hash);
            *k += 1;
            return id(&[n, d.kind.as_str(), &extra]);
        }
        id(&[n, d.kind.as_str()])
    }).collect()
}

thread_local! {
    /// What names meant in the file that this thread looked at last.
    static LAST: std::cell::RefCell<Last> = Default::default();
}

#[derive(Default)]
struct Last {
    project: u64,
    file: u32,
    /// Definitions that have imports of their own.
    homes: Vec<u32>,
    names: FxHashMap<u32, FxHashMap<Box<str>, Vec<Found>>>,
}

/// Of a file: definitions that say which type they are for, with that type;
/// types with what they extend; and what is implemented for any type.
type Owned = (Vec<(u32, Option<Kind>)>, Vec<(Kind, Kind)>, Vec<Kind>);

/// The module or function whose names an import adds to. None for the file.
fn home(x: &Outline, i: Import) -> Option<u32> {
    // `module.exports = function () {}` is of the file, though it is in what it exports.
    if i.mechanism() == ImportMechanism::ReExport { return None; }
    std::iter::successors(i.in_def(), |d| x.def(*d).parent).find(|d| matches!(x.def(*d).kind, SymbolKind::Module | SymbolKind::Function | SymbolKind::Method | SymbolKind::Constructor))
}

/// Files that see each other's names without importing them, as those of a Go
/// package do: the group of each file, and the definitions in a group by name.
struct Shared { of: Vec<u32>, names: FxHashMap<(u32, u64), Vec<(u32, u32)>> }

/// Places one question has already looked: file and name. Each is examined
/// once, which bounds the search and ends cycles of re-exports.
type Seen = FxHashSet<(u32, u64)>;

/// What the nearest imports with an answer say, each with its distance.
fn first_of(imports: &[(usize, usize)], says: impl Fn(usize) -> Vec<Found>) -> Vec<Found> {
    imports.chunk_by(|a, b| a.0 == b.0).map(|v| v.iter().flat_map(|x| says(x.1)).collect()).find(|v: &Vec<Found>| !v.is_empty()).unwrap_or_default()
}

/// How many inline modules enclose a definition's contents.
fn nesting(f: &Outline, mut at: Option<u32>) -> Vec<&str> {
    let mut v = vec![];
    while let Some(d) = at.map(|i| f.def(i)) { if d.kind == SymbolKind::Module { v.push(d.name); } at = d.parent; }
    v.reverse();
    v
}

use crate::types::{At, Kind, Ty, library::Library};

/// What a member is asked for: one name may be a field and a method.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Want { Call, Value }

/// The name of what `module.exports = x` exports.
const WHOLE: &str = "export=";

impl Project {
    /// `prev` lets unchanged files keep their ids, and their import targets
    /// too unless `resolve` says that files or configuration changed.
    pub fn new(e: &Engine, input: Vec<(Stamp, Option<Arc<Outline>>, Vec<Arc<IndexedFacts>>)>, prev: Option<&Project>, resolve: bool) -> Self {
        let index: FxHashMap<String, u32> = input.iter().enumerate().map(|(i, x)| (x.0.path.clone(), i as u32)).collect();
        let paths: Vec<String> = input.iter().map(|x| x.0.path.clone()).collect();
        let known: Vec<Option<Arc<Outline>>> = input.iter().map(|x| x.1.clone()).collect();
        let view = View { facts: &known, index: &index, root: e.root(), paths: &paths, read: Default::default() };
        let resolvers: Vec<Arc<dyn ImportResolver>> = match prev.filter(|_| !resolve) { Some(p) => p.resolvers.clone(), None => e.modules.languages.iter().map(|l| l.resolver(&view)).collect() };
        let files: Vec<File> = input.into_par_iter().map(|(s, facts, views)| {
            let lang = e.modules.languages.iter().position(|l| l.matches(&s.path));
            let find = |f: &Outline, l: usize| -> Arc<Vec<Vec<ImportTarget>>> { Arc::new(f.imports().map(|i| {
                let i = i.fact();
                let inside = nesting(f, i.in_def);
                if inside.is_empty() { return resolvers[l].resolve(&s.path, &i, &view); }
                resolvers[l].resolve(&s.path, &ImportFact { specifier: resolvers[l].from_top(&i.specifier, &inside), ..i }, &view)
            }).collect()) };
            if let Some(p) = prev && let Some(o) = p.file(&s.path) && o.blob == s.blob {
                let targets = match (&facts, lang) { (Some(f), Some(l)) if resolve => find(f, l), _ => o.targets.clone() };
                return File { path: s.path, blob: s.blob, key: s.key, facts, views, id: o.id, ids: o.ids.clone(), targets, lang };
            }
            let (mut ids, mut targets) = (vec![], Arc::new(vec![]));
            if let Some(f) = &facts {
                ids = symbol_ids(&s.path, f);
                if let Some(l) = lang { targets = find(f, l); }
            }
            File { id: file_id(&s.path), path: s.path, blob: s.blob, key: s.key, facts, views, ids: Arc::new(ids), targets, lang }
        }).collect();
        let mut shared = Shared { of: vec![NONE; files.len()], names: Default::default() };
        let mut groups: FxHashMap<(usize, &str), u32> = FxHashMap::default();
        for (fi, f) in files.iter().enumerate() {
            let (Some(l), group) = (f.lang, groups.len() as u32) else { continue };
            let dir = f.path.rfind('/').map_or("", |i| &f.path[..i]);
            shared.of[fi] = *groups.entry((l, dir)).or_insert_with(|| {
                let mut v: Vec<u32> = resolvers[l].same_scope(&f.path, &view).iter().filter_map(|p| index.get(p).copied()).collect();
                if v.is_empty() { return NONE; }
                if !v.contains(&(fi as u32)) { v.push(fi as u32); }
                for m in v {
                    let Some(x) = &files[m as usize].facts else { continue };
                    for (i, d) in x.defs().filter(|(_, d)| d.parent.is_none() && d.owner.is_none()) { shared.names.entry((group, h(d.name))).or_default().push((m, i)); }
                }
                group
            });
        }
        let configs = view.read.into_inner().unwrap().into_iter().collect::<Vec<_>>();
        let configs = if configs.is_empty() { prev.map(|p| p.configs.clone()).unwrap_or_default() } else { configs };
        let l = |l| e.config.limits.size(l);
        let mut p = Project { ready: 0, semantics: e.modules.languages.iter().map(|l| l.semantics()).collect(), sees: e.modules.languages.iter().map(|l| l.semantics().sees.iter().filter_map(|s| e.modules.languages.iter().position(|o| o.id() == *s)).collect()).collect(), rounds: l(&ROUNDS), guesses: l(&GUESSES), deep: l(&super::types::DEEP) as u8, memo: (0..64).map(|_| Default::default()).collect(), within: Default::default(), declared: Default::default(), blanket: vec![], stand_ins: Default::default(), configs, files, index, members: Default::default(), owned: Default::default(), holders: Default::default(), bases: Default::default(), libraries: e.modules.languages.iter().map(|l| Library::new(l.library())).collect(), methods: Default::default(), monikers: Default::default(), shared, for_all: Default::default(), modules: Default::default(), resolvers, root: e.root().into(), paths };
        p.link_tables();
        p.link_declared();
        p.link_within();
        p.link_owners();
        p.link_heritage();
        p.link_added();
        p.link_stand_ins();
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        p.ready = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        p
    }
    fn link_declared(&mut self) {
        for f in 0..self.files.len() as u32 {
            let Some(x) = self.facts(f) else { continue };
            let v: Vec<u32> = x.imports().enumerate().filter(|(_, i)| i.mechanism() == ImportMechanism::Mod).flat_map(|(i, _)| self.target_files(f, i)).filter(|t| *t != f).collect();
            for t in v { self.declared.entry(t).or_insert(f); }
        }
    }
    /// Follow paths through re-exports. One may depend on another, so repeat
    /// until nothing changes; real chains are short.
    fn link_within(&mut self) {
        let keys: FxHashSet<(u32, Vec<String>)> = self.files.iter().flat_map(|f| f.targets.iter().flatten()).filter_map(|t| match t { ImportTarget::Within { file, path } => Some((*self.index.get(file)?, path.clone())), _ => None }).collect();
        for _ in 0..self.rounds {
            let next: FxHashMap<_, _> = keys.par_iter().map(|k| (k.clone(), self.follow(k.0, &k.1))).collect();
            if next == self.within { break; }
            self.within = next;
            self.memo.iter().for_each(|m| m.lock().unwrap().clear());
        }
    }
    /// No build can use an import that leads to two places at once, or two of
    /// one name side by side: each has one of them. Where that may be something
    /// outside of the project, what is here only stands in for it.
    fn link_stand_ins(&mut self) {
        let outside = |t: &[ImportTarget]| !t.is_empty() && t.iter().all(|t| matches!(t, ImportTarget::Package { .. }));
        let found: Vec<(u32, u32)> = (0..self.files.len() as u32).into_par_iter().flat_map_iter(|f| {
            let (Some(x), targets) = (self.facts(f), &self.files[f as usize].targets) else { return vec![] };
            let mut out = vec![];
            for t in targets.iter().filter(|t| t.len() > 1).flatten() {
                if let ImportTarget::Within { file, path } = t && let (Some(i), Some(n)) = (self.index.get(file), path.first()) { out.extend(self.follow(*i, std::slice::from_ref(n))); }
            }
            let mut from_outside: FxHashSet<(Option<u32>, &str)> = Default::default();
            for (i, imp) in x.imports().enumerate() { if targets.get(i).is_some_and(|t| outside(t)) { from_outside.extend(imp.names().filter(|n| !n.alias().is_empty()).map(|n| (home(x, imp), n.alias()))); } }
            if !from_outside.is_empty() {
                for (i, imp) in x.imports().enumerate().filter(|(i, _)| targets.get(*i).is_some_and(|t| !outside(t))) {
                    for n in imp.names().filter(|n| from_outside.contains(&(home(x, imp), n.alias()))) { out.extend(self.import_name(f, i, n.name())); }
                }
            }
            out.into_iter().filter_map(|v| match v { Found::Def(f, d) => Some((f, d)), _ => None }).collect()
        }).collect();
        let held: Vec<(u32, u32)> = found.iter().flat_map(|(file, def)| self.holders(Kind { file: *file, def: *def })).copied().collect();
        self.stand_ins = found.into_iter().chain(held).collect();
    }
    /// How sure it is that a name in definition `at` of file `f` means `found`.
    pub fn trust(&self, f: u32, at: Option<u32>, found: &[Found]) -> Confidence {
        if self.stand_ins.is_empty() { return Confidence::Scoped; }
        let around = |f: u32, d: Option<u32>| std::iter::successors(d, move |d| self.def(f, *d).parent);
        // Beside it, or in it, there is nothing else that could be meant.
        let near = |g: u32, m: u32| f == g && around(f, at).any(|a| a == m || Some(a) == self.def(g, m).parent);
        let may = |x: &Found| matches!(x, Found::Def(g, d) if around(*g, Some(*d)).find(|d| self.stand_ins.contains(&(*g, *d))).is_some_and(|m| !near(*g, m)));
        if found.iter().any(may) { Confidence::Heuristic } else { Confidence::Scoped }
    }
    /// The same for a name in import statement `i`. One that leads to a single
    /// place means what is written there, whatever else has its name elsewhere.
    pub fn trust_import(&self, f: u32, i: usize, at: Option<u32>, found: Found) -> Confidence {
        let direct = |x: Found| matches!((x, found), (Found::Module(m), Found::Def(g, d)) if g == m && self.def(g, d).parent.is_none()) || matches!((x, found), (Found::Def(m, o), Found::Def(g, d)) if g == m && self.def(g, d).parent == Some(o));
        if self.files[f as usize].targets.get(i).is_some_and(|t| t.len() == 1) && self.targets(f, i).any(direct) { Confidence::Scoped } else { self.trust(f, at, &[found]) }
    }
    fn follow(&self, file: u32, path: &[String]) -> Vec<Found> {
        path.iter().fold(vec![Found::Module(file)], |cur, s| self.descend(cur, &[], s, self.deep, &mut Seen::default()))
    }
    /// What an import statement names before its individual names are looked up.
    pub(crate) fn targets<'a>(&'a self, f: u32, i: usize) -> impl Iterator<Item = Found> + 'a {
        self.files[f as usize].targets.get(i).into_iter().flatten().flat_map(|t| match t {
            ImportTarget::File(p) => self.index.get(p).map(|i| vec![Found::Module(*i)]).unwrap_or_default(),
            ImportTarget::Within { file, path } => self.index.get(file).and_then(|i| self.within.get(&(*i, path.clone()))).cloned().unwrap_or_default(),
            _ => vec![],
        })
    }
    /// The files behind one target, for file-level dependencies.
    pub fn files_of(&self, t: &ImportTarget) -> Vec<u32> {
        match t {
            ImportTarget::File(p) => self.index.get(p).copied().into_iter().collect(),
            ImportTarget::Within { file, path } => {
                let Some(i) = self.index.get(file).copied() else { return vec![] };
                let mut v: Vec<u32> = self.within.get(&(i, path.clone())).into_iter().flatten().map(|x| match x { Found::Def(f, _) | Found::Module(f) => *f }).collect();
                if v.is_empty() { v.push(i); }
                v.sort_unstable();
                v.dedup();
                v
            }
            _ => vec![],
        }
    }
    /// Definitions that file `f` makes for all others, and the modules that it
    /// declares.
    fn made_for_all(&self, f: u32) -> (Vec<u32>, Vec<u32>) {
        let file = &self.files[f as usize];
        let (Some(x), Some(l)) = (&file.facts, file.lang) else { return Default::default() };
        let top = |d: &Def| d.parent.is_none() && d.owner.is_none();
        let modules = x.defs().filter(|(_, d)| top(d) && d.kind == SymbolKind::Module).map(|d| d.0).collect();
        let all = self.resolvers[l].for_all(&file.path) && x.imports().next().is_none() && x.defs().all(|(_, d)| d.hidden || d.parent.is_some() || d.signature.starts_with("declare"));
        let said: FxHashSet<&str> = x.holds().filter(|h| h.of == NONE).filter_map(|h| h.name.strip_prefix(FOR_ALL)).collect();
        (x.defs().filter(|(_, d)| top(d) && (all || said.contains(d.name))).map(|d| d.0).collect(), modules)
    }
    fn link_tables(&mut self) {
        for f in 0..self.files.len() as u32 {
            let Some(l) = self.files[f as usize].lang else { continue };
            let (names, modules) = self.made_for_all(f);
            for d in names { let n = h(self.def(f, d).name); self.for_all.entry((l, n)).or_default().push((f, d)); }
            for d in modules { let n = h(self.def(f, d).name.trim_matches(['"', '\''])); self.modules.entry((l, n)).or_default().push((f, d)); }
        }
        for (fi, f) in self.files.iter().enumerate() {
            let Some(x) = &f.facts else { continue };
            for (di, d) in x.defs() {
                if d.kind == SymbolKind::Method { self.methods.entry(h(d.name)).or_default().push((fi as u32, di)); }
            }
        }
        let mut m: FxHashMap<u64, NodeId> = FxHashMap::default();
        for f in &self.files {
            for v in &f.views {
                let known: FxHashSet<u32> = v.symbols.iter().map(|s| s.moniker).collect();
                for o in v.occurrences.iter().filter(|o| o.is_definition) {
                    let mk = &v.monikers[o.moniker as usize];
                    if let Some(id) = f.def_at(&o.span) { m.insert(h(mk), id); }
                    else if f.is_whole(v, o) { m.insert(h(mk), f.id); }
                    else if known.contains(&o.moniker) { m.entry(h(mk)).or_insert_with(|| NodeId::of(&["view-symbol", &f.path, mk])); }
                }
            }
        }
        self.monikers = m;
    }
    fn owned_in(&self, f: u32, x: &Outline) -> Owned {
        // An `impl` block, or a method that names its owner.
        let outside: Vec<(u32, Option<Kind>)> = x.defs().filter(|(_, d)| d.kind == SymbolKind::Impl || d.owner.is_some()).map(|(i, _)| (i, self.owner_of(f, x, i))).collect();
        let mut blanket = vec![];
        let bases = x.bases().filter_map(|b| {
            // Embedded fields are definitions of their own.
            let at = if x.def(b.of).kind == SymbolKind::Field { x.def(b.of).parent? } else { b.of };
            let d = x.def(at);
            let me = if d.kind == SymbolKind::Impl { outside.iter().find(|o| o.0 == at)?.1 } else if d.kind.is_type() { Some(Kind { file: f, def: at }) } else { return None };
            // `impl<T: Clone> Show for T`.
            let any = me.is_none() && d.kind == SymbolKind::Impl && crate::facts::blanket(d.signature, d.name);
            if me.is_none() && !any { return None; }
            let v = match b.qualifier { None => self.scope(f, b.name, NONE), Some(q) => self.by_path(f, NONE, q, b.name, 1).unwrap_or_default() };
            let to = self.a_type(&v).or_else(|| self.renamed(&v, 1))?;
            let Some(me) = me else { blanket.push(to); return None };
            (to != me).then_some((me, to))
        }).collect();
        (outside, bases, blanket)
    }
    /// The type that an `impl` block is for, or that a method says it is of.
    fn owner_of(&self, f: u32, x: &Outline, i: u32) -> Option<Kind> {
        let d = x.def(i);
        let (block, at) = (d.kind == SymbolKind::Impl, d.parent.unwrap_or(NONE));
        // `impl crate::Store`: where that is stands before the name.
        if block && let Some(h) = self.held(f, i, "").filter(|h| h.contains('/')) && let Ty::Def(k, _) = self.value(At { file: f, def: at, made: &[] }, h, 0) { return Some(k); }
        self.a_type(&self.scope(f, if block { d.name } else { d.owner? }, at))
    }
    /// Finds the types that members and ancestors belong to, wherever they are.
    fn link_owners(&mut self) {
        let all: Vec<Owned> = (0..self.files.len() as u32).into_par_iter().map(|f| self.facts(f).map_or_else(Default::default, |x| self.owned_in(f, x))).collect();
        for (f, (outside, bases, blanket)) in all.into_iter().enumerate() {
            let f = f as u32;
            self.blanket.extend(blanket);
            // `interface Row` written twice is one, and so are a class and an interface.
            if let Some(x) = self.files[f as usize].facts.clone() && self.semantics(f).declarations_merge {
                for (i, d) in x.defs().filter(|(_, d)| d.kind == SymbolKind::Interface) {
                    for j in self.named(f, d.name).filter(|j| { let o = x.def(*j); *j != i && o.parent == d.parent && matches!(o.kind, SymbolKind::Interface | SymbolKind::Class) }).collect::<Vec<_>>() {
                        let k = Kind { file: f, def: j };
                        self.holders.entry(k).or_default().push((f, i));
                        for (m, p) in x.defs().filter(|(_, p)| p.parent == Some(i)) { self.owned.entry((k, h(p.name))).or_default().push((f, m)); }
                    }
                }
            }
            for (b, k) in bases { let v = self.bases.entry(b).or_default(); if !v.contains(&k) { v.push(k); } }
            let to: FxHashMap<u32, Option<Kind>> = outside.into_iter().collect();
            if to.is_empty() { continue; }
            let Some(x) = self.files[f as usize].facts.clone() else { continue };
            for (i, d) in x.defs() {
                let own = to.get(&i);
                if d.kind == SymbolKind::Impl { if let Some(Some(k)) = own { self.holders.entry(*k).or_default().push((f, i)); } continue; }
                let Some(k) = own.or_else(|| to.get(&d.parent?)) else { continue };
                match k {
                    Some(k) => self.owned.entry((*k, h(d.name))).or_default().push((f, i)),
                    None => { let o = d.owner.or_else(|| d.parent.map(|p| x.def(p).name)).unwrap_or(""); self.members.entry((h(o), h(d.name))).or_default().push((f, i)) }
                }
            }
        }
    }
    /// `Cup.open = open_it` gives a class a part from outside, and an
    /// interface that everyone sees may be written in several files.
    fn link_added(&mut self) {
        let here = |v: Vec<Found>| v.into_iter().find_map(|x| match x { Found::Def(f, d) if self.def(f, d).kind.is_callable() => Some((f, d)), _ => None });
        let mut added: Vec<((Kind, u64), (u32, u32))> = (0..self.files.len() as u32).into_par_iter().flat_map_iter(|f| {
            let v = self.facts(f).into_iter().flat_map(|x| x.holds()).filter(|e| e.of == NONE && !e.name.starts_with(FOR_ALL) && !e.name.starts_with(GIVEN)).filter_map(|e| {
                let (of, name) = e.name.rsplit_once('.')?;
                let find = |p: &str| match p.rsplit_once('.') { Some((q, n)) => self.by_path(f, NONE, q, n, 1).unwrap_or_default(), None => self.scope(f, p, NONE) };
                let k = self.a_type(&find(of))?;
                if !self.inherited(k, name, Want::Call, 6, false).is_empty() { return None; }
                Some(((k, h(name)), here(find(e.holds))?))
            }).collect::<Vec<_>>();
            v
        }).collect();
        for all in self.for_all.values().filter(|v| v.len() > 1) {
            let same: Vec<(u32, u32)> = all.iter().copied().filter(|(f, d)| self.def(*f, *d).kind == SymbolKind::Interface).collect();
            for a in &same { for b in same.iter().filter(|b| b.0 != a.0) {
                let x = self.facts(b.0).unwrap();
                added.extend(x.defs().filter(|(_, p)| p.parent == Some(b.1)).map(|(m, p)| ((Kind { file: a.0, def: a.1 }, h(p.name)), (b.0, m))));
            } }
        }
        for (k, to) in added { let v = self.owned.entry(k).or_default(); if !v.contains(&to) { v.push(to); } }
    }
    /// Classes that extend what a call gives: see [`HERITAGE`].
    fn link_heritage(&mut self) {
        let kinds = |t: Ty| -> Vec<Kind> { match t { Ty::Def(k, _) => vec![k], Ty::Any(v) => v.into_iter().filter_map(|t| match t { Ty::Def(k, _) => Some(k), _ => None }).collect(), _ => vec![] } };
        let found: Vec<(Kind, Vec<Kind>)> = (0..self.files.len() as u32).into_par_iter().flat_map_iter(|f| {
            let first = format!("{HERITAGE}0");
            let v = self.facts(f).into_iter().flat_map(|x| x.holds()).filter(|h| h.name == first && h.holds != "@").map(|h| {
                let me = Kind { file: f, def: h.of };
                let mut out = vec![];
                for i in 0..9 {
                    let Some(e) = self.held(f, h.of, &format!("{HERITAGE}{i}")) else { break };
                    let is = |e: &str| kinds(self.value(At { file: f, def: self.def(f, h.of).parent.unwrap_or(NONE), made: &[] }, e, 0));
                    let mut v = is(e);
                    // The class itself comes back, not something of it.
                    if v.is_empty() && let Some((p, _)) = e.split_once('(') {
                        let by = match p.rsplit_once('.') { Some((q, n)) => self.by_path(f, NONE, q, n, 1).unwrap_or_default(), None => self.scope(f, p, NONE) };
                        v.extend(by.into_iter().filter_map(|x| { let Found::Def(g, d) = x else { return None }; self.a_type(&self.scope(g, self.held(g, d, "")?, d)) }));
                    }
                    let on = v.iter().any(|k| self.held(k.file, k.def, &first) == Some("@"));
                    out.extend(v.into_iter().filter(|k| *k != me));
                    if !on { break; }
                }
                (me, out)
            }).collect::<Vec<_>>();
            v
        }).collect();
        for (k, all) in found { let v = self.bases.entry(k).or_default(); for b in all { if !v.contains(&b) { v.push(b); } } }
    }
    pub(super) fn outside_members(&self, owner: &str, name: &str) -> Vec<(u32, u32)> { self.members.get(&(h(owner), h(name))).cloned().unwrap_or_default() }
    pub(super) fn owned(&self, k: Kind, name: &str) -> &[(u32, u32)] { self.owned.get(&(k, h(name))).map_or(&[], |v| v) }
    /// What traits that anything has offer under this name.
    pub(super) fn anyones(&self, name: &str) -> Option<(Kind, Vec<(u32, u32)>)> { self.blanket.iter().find_map(|b| Some((*b, self.inherited(*b, name, Want::Call, 1, false))).filter(|x| !x.1.is_empty())) }
    pub(super) fn holders(&self, k: Kind) -> &[(u32, u32)] { self.holders.get(&k).map_or(&[], |v| v) }
    pub(super) fn bases(&self, k: Kind) -> &[Kind] { self.bases.get(&k).map_or(&[], |v| v) }
    pub fn file(&self, path: &str) -> Option<&File> { self.index.get(path).map(|i| &self.files[*i as usize]) }
    pub fn file_index(&self, path: &str) -> Option<u32> { self.index.get(path).copied() }
    pub fn moniker(&self, m: &str) -> Option<NodeId> { self.monikers.get(&h(m)).copied() }
    pub(crate) fn facts(&self, f: u32) -> Option<&Outline> { self.files[f as usize].facts.as_deref() }
    pub fn def(&self, f: u32, d: u32) -> Def<'_> { self.facts(f).unwrap().def(d) }
    pub fn found_id(&self, x: Found) -> NodeId {
        match x { Found::Def(f, d) => self.files[f as usize].ids[d as usize], Found::Module(f) => self.files[f as usize].id }
    }

    /// Definitions named `n` in file `f`.
    fn named(&self, f: u32, n: &str) -> impl Iterator<Item = u32> + use<'_> { self.facts(f).map(|x| x.named(n)).into_iter().flatten() }
    fn target_files<'a>(&'a self, f: u32, i: usize) -> impl Iterator<Item = u32> + 'a {
        self.files[f as usize].targets.get(i).into_iter().flatten().filter_map(|t| match t { ImportTarget::File(p) => self.index.get(p).copied(), _ => None })
    }
    /// What `name` means to someone importing from `f`: its own definitions and
    /// named re-exports first, then glob re-exports, nearest first.
    fn export(&self, f: u32, name: &str, seen: &mut Seen) -> Vec<Found> { self.offered(f, name, false, seen) }
    /// As [`Self::export`]; `open` leaves out what `f` keeps to itself.
    fn offered(&self, f: u32, name: &str, open: bool, seen: &mut Seen) -> Vec<Found> {
        let (key, whole) = ((f, asked(name, open)), seen.is_empty());
        let shard = &self.memo[(key.1 % self.memo.len() as u64) as usize];
        // A nested search must not look: whether another thread has already
        // stored the full answer would then decide the result.
        if whole && let Some(v) = shard.lock().unwrap().get(&key) { return v.clone(); }
        let mut out = self.direct(f, name, open, seen);
        let (mut visited, mut level) = (FxHashSet::from_iter([(f, open)]), vec![(f, open)]);
        while out.is_empty() && !level.is_empty() {
            let mut next = Vec::new();
            for (m, open) in level {
                let Some(x) = self.facts(m) else { continue };
                for (i, imp) in x.imports().enumerate().filter(|(_, i)| i.exported() && !(open && i.hidden()) && i.names().any(|n| n.is_all()) && home(x, *i).is_none()) {
                    for t in self.targets(m, i).collect::<Vec<_>>() {
                        match t {
                            Found::Module(t) => {
                                let open = open || !self.within_file(t, m);
                                if visited.insert((t, open)) { out.extend(self.direct(t, name, open, seen)); next.push((t, open)); }
                            }
                            d => out.extend(self.all_of(d, name, m, imp.in_def(), open, seen)),
                        }
                    }
                }
            }
            level = next;
        }
        out.sort();
        out.dedup();
        // A search cut short by `seen` proves nothing about absence.
        if whole { shard.lock().unwrap().insert(key, out.clone()); }
        out
    }
    /// Does `inner` see what `outer` keeps to itself?
    fn within_file(&self, outer: u32, inner: u32) -> bool {
        let file = |f: u32| &self.files[f as usize];
        outer == inner || file(inner).lang.is_none_or(|l| self.resolvers[l].within(&file(outer).path, &file(inner).path))
    }
    /// What `name` is to code in `by` that takes all there is in `d`, which is
    /// no file. `open` if it is to be passed on.
    fn all_of(&self, d: Found, name: &str, by: u32, in_def: Option<u32>, open: bool, seen: &mut Seen) -> Vec<Found> {
        match d {
            Found::Def(f, m) if self.def(f, m).kind == SymbolKind::Module => {
                let within = f == by && std::iter::successors(in_def, |i| self.def(f, *i).parent).any(|i| i == m);
                self.inside(f, m, name, open || !within, seen)
            }
            d => self.descend(vec![d], &[], name, self.deep, seen),
        }
    }
    /// What `name` is in a module written in place, as [`Self::offered`] says
    /// it of a file.
    fn inside(&self, f: u32, module: u32, name: &str, open: bool, seen: &mut Seen) -> Vec<Found> {
        if !seen.insert((f, asked(name, open) ^ (module as u64 + 1) << 1)) { return vec![]; }
        let Some(x) = self.facts(f) else { return vec![] };
        let mut out: Vec<Found> = self.named(f, name).filter(|c| { let c = x.def(*c); c.parent == Some(module) && c.kind != SymbolKind::Impl && !(open && c.hidden) }).map(|c| Found::Def(f, c)).collect();
        if !out.is_empty() { return out; }
        let own = || x.imports().enumerate().filter(|(_, i)| i.exported() && !(open && i.hidden()) && home(x, *i) == Some(module));
        for (i, imp) in own() { for n in imp.names().filter(|n| n.is_known_as(name)) { out.extend(self.imported(f, i, n.name(), seen)); } }
        if !out.is_empty() { return out; }
        for (i, imp) in own().filter(|(_, i)| i.names().any(|n| n.is_all())) {
            for t in self.targets(f, i).collect::<Vec<_>>() {
                out.extend(match t { Found::Module(t) => self.offered(t, name, open || !self.within_file(t, f), seen), d => self.all_of(d, name, f, imp.in_def(), open, seen) });
            }
        }
        out
    }
    fn direct(&self, f: u32, name: &str, open: bool, seen: &mut Seen) -> Vec<Found> {
        if !seen.insert((f, asked(name, open))) { return vec![]; }
        let Some(x) = self.facts(f) else { return vec![] };
        let mut out: Vec<Found> = self.named(f, name).filter(|d| { let d = x.def(*d); d.parent.is_none() && d.owner.is_none() && d.kind != SymbolKind::Impl && !(open && d.hidden) }).map(|d| Found::Def(f, d)).collect();
        if name == "default" && out.is_empty() {
            out.extend(x.defs().filter(|(_, d)| d.parent.is_none() && d.signature.starts_with("export default")).map(|(i, _)| Found::Def(f, i)));
        }
        // `mod x;` declares both a module and its file; prefer the file.
        if let [Found::Def(_, d)] = out[..] && x.def(d).kind == SymbolKind::Module
            && let Some(m) = x.imports().position(|i| i.mechanism() == ImportMechanism::Mod && i.names().any(|n| n.is_known_as(name))).and_then(|i| self.target_files(f, i).next())
        { return vec![Found::Module(m)]; }
        if !out.is_empty() { return out; }
        for (i, imp) in x.imports().enumerate().filter(|(_, i)| i.exported() && !(open && i.hidden()) && !name.is_empty() && home(x, *i).is_none()) {
            for n in imp.names().filter(|n| n.is_known_as(name)) { out.extend(self.imported(f, i, n.name(), seen)); }
        }
        out
    }
    /// Definitions of this name that stand in nothing else.
    fn at_top(&self, f: u32, name: &str) -> Vec<Found> { self.named(f, name).filter(|d| self.def(f, *d).parent.is_none()).map(|d| Found::Def(f, d)).collect() }
    /// What the thing `name` is that import `i` of file `f` brings in.
    fn imported(&self, f: u32, i: usize, name: &str, seen: &mut Seen) -> Vec<Found> {
        let x = self.facts(f).unwrap();
        let imp = x.import(i);
        let specifier = imp.specifier();
        // `use kind::A` where the function around has a module of that name.
        if let Some(d) = imp.in_def() && imp.mechanism() == ImportMechanism::Use && let first = specifier.split("::").next().unwrap_or("") && let Some(m) = self.named(f, first).find(|m| { let m = self.def(f, *m); m.kind == SymbolKind::Module && m.parent == Some(d) && self.def(f, d).kind.is_callable() }) {
            let rest: Vec<&str> = specifier.split("::").skip(1).collect();
            return self.descend(vec![Found::Def(f, m)], &rest, name, self.deep, seen);
        }
        if specifier.is_empty() && imp.mechanism() == ImportMechanism::ReExport {
            // `export { a }`: a name of this very file.
            let own = self.at_top(f, name);
            if !own.is_empty() { return own; }
            return x.imports().enumerate().filter(|(k, y)| *k != i && !y.specifier().is_empty()).flat_map(|(k, y)| y.names().filter(|m| m.is_known_as(name)).map(move |m| (k, m.name()))).flat_map(|(k, m)| self.imported(f, k, m, seen)).collect();
        }
        let mut out = Vec::new();
        for t in self.targets(f, i).collect::<Vec<_>>() { out.extend(self.of_target(f, specifier, t, name, seen)); }
        if out.is_empty() { self.by_specifier(f, i, specifier, name, seen) } else { out }
    }
    /// What `name` is in one of the targets of an import.
    fn of_target(&self, f: u32, specifier: &str, t: Found, name: &str, seen: &mut Seen) -> Vec<Found> {
        if name == "*" {
            // `require` gives what a module puts in the place of itself.
            let v = match t { Found::Module(m) if m != f => self.direct(m, WHOLE, false, seen), _ => vec![] };
            return if v.is_empty() { vec![t] } else { v };
        }
        let Found::Module(m) = t else { return self.descend(vec![t], &[], name, self.deep, seen) };
        // `use self::x` inside the file that defines x.
        if m == f {
            let own = self.at_top(f, name);
            return if own.is_empty() { self.direct(f, name, false, seen) } else { own };
        }
        if self.files[f as usize].lang.is_some_and(|l| self.resolvers[l].names_file(&self.files[f as usize].path, specifier, name, &self.files[m as usize].path)) { return vec![t]; }
        let v = self.export(m, name, seen);
        if v.is_empty() && name == "default" { self.direct(m, WHOLE, false, seen) } else { v }
    }
    /// The same where no target has it, going by how the import is written.
    fn by_specifier(&self, f: u32, i: usize, specifier: &str, name: &str, seen: &mut Seen) -> Vec<Found> {
        if !specifier.is_empty() && !specifier.starts_with('.') && let Some(l) = self.files[f as usize].lang && let Some(v) = self.modules.get(&(l, h(specifier))) {
            let v: Vec<Found> = v.iter().map(|(f, d)| Found::Def(*f, *d)).collect();
            return if name == "*" { v } else { self.descend(v, &[], name, self.deep, seen) };
        }
        let mut out = vec![];
        if name != "*" {
            let stem = |p: &str| { let s = p.rsplit('/').next().unwrap_or(p).split('.').next().unwrap_or("").to_string(); if self.semantics(f).index_files.contains(&s.as_str()) { p.rsplit('/').nth(1).unwrap_or("").to_string() } else { s } };
            out.extend(self.target_files(f, i).filter(|t| stem(&self.files[*t as usize].path) == name).map(Found::Module));
        }
        // `use a_crate as x`: the name is the target itself.
        if out.is_empty() && specifier.is_empty() && self.facts(f).is_some_and(|x| x.import(i).mechanism() == ImportMechanism::Use) { out.extend(self.targets(f, i)); }
        // `use a::Type::Variant`.
        if out.is_empty() && let Some(last) = specifier.rsplit("::").next().filter(|l| l.starts_with(char::is_uppercase)) {
            out = self.descend(self.targets(f, i).collect(), &[], name, self.deep, seen);
            if out.is_empty() { out.extend(self.member(last, name, f).into_iter().map(|(f, d)| Found::Def(f, d))); }
        }
        out
    }
    /// What an unqualified name means at a point in file `f`.
    pub(crate) fn scope(&self, f: u32, name: &str, in_def: u32) -> Vec<Found> {
        let Some(x) = self.facts(f) else { return vec![] };
        let chain: Vec<u32> = std::iter::successors((in_def != NONE).then_some(in_def), |i| x.def(*i).parent).collect();
        if let Some((_, v)) = self.around(f, x, name, &chain).filter(|(depth, _)| !self.is_hidden(f, x, name, &chain, *depth)) {
            // A `mod x;` definition stands for the file it names.
            if let [Found::Def(_, d)] = v[..] && x.def(d).kind == SymbolKind::Module && x.def(d).parent.is_none() {
                let e = self.export(f, name, &mut Seen::default());
                if !e.is_empty() { return e; }
            }
            // The value of a custom property comes from whatever element is
            // around, so that of this file does not hide those of others.
            if let [Found::Def(_, d), ..] = v[..] && x.def(d).kind == SymbolKind::CustomProperty && let Some(all) = self.files[f as usize].lang.and_then(|l| self.for_all.get(&(l, h(name)))) {
                return all.iter().map(|x| Found::Def(x.0, x.1)).collect();
            }
            return v;
        }
        // The rest is the same wherever the same imports hold, and names repeat.
        if self.ready == 0 { return self.scope_beyond(f, x, name, &chain); }
        let (at, known) = LAST.with_borrow_mut(|c| {
            if (c.project, c.file) != (self.ready, f) { *c = Last { project: self.ready, file: f, homes: x.imports().filter_map(|i| home(x, i)).collect(), names: Default::default() }; }
            // `chain` is empty where it is not known from where the name is asked.
            let at = if c.homes.is_empty() { NONE } else { chain.iter().find(|d| c.homes.contains(d)).copied().unwrap_or(if chain.is_empty() { NONE } else { NONE - 1 }) };
            (at, c.names.get(&at).and_then(|n| n.get(name)).cloned())
        });
        known.unwrap_or_else(|| {
            let v = self.scope_beyond(f, x, name, &chain);
            LAST.with_borrow_mut(|c| if (c.project, c.file) == (self.ready, f) { c.names.entry(at).or_default().insert(name.into(), v.clone()); });
            v
        })
    }
    /// The definitions of a name in what is around, `chain`, the innermost
    /// ones, and how deep they stand.
    fn around(&self, f: u32, x: &Outline, name: &str, chain: &[u32]) -> Option<(usize, Vec<Found>)> {
        let mut best: Option<(usize, Vec<Found>)> = None;
        // `enum Size { Big, Large = Big + 1 }`.
        let bare = |p: u32| chain.contains(&p) && !self.semantics(f).separate_names;
        for d in self.named(f, name) {
            let q = x.def(d);
            let (part, variant) = (q.kind.is_member(), q.kind == SymbolKind::EnumMember);
            if q.kind == SymbolKind::Impl || q.owner.is_some() { continue; }
            let depth = match q.parent {
                None if part && !variant => continue,
                None => 0,
                Some(p) if (part || x.def(p).kind.is_type() || x.def(p).kind == SymbolKind::Impl) && !(variant && bare(p)) => continue,
                Some(p) => match chain.iter().position(|y| *y == p) { Some(k) => chain.len() - k, None => continue },
            };
            match &mut best {
                Some((b, v)) if *b == depth => v.push(Found::Def(f, d)),
                Some((b, _)) if *b > depth => {}
                _ => best = Some((depth, vec![Found::Def(f, d)])),
            }
        }
        best
    }
    /// What a function imports itself hides what the file has at `depth`.
    fn is_hidden(&self, f: u32, x: &Outline, name: &str, chain: &[u32], depth: usize) -> bool {
        let deeper = |h: &u32| chain.iter().position(|y| y == h).is_some_and(|k| chain.len() - k > depth);
        let some = !chain.is_empty() && (self.ready == 0 || LAST.with_borrow(|c| (c.project, c.file) != (self.ready, f) || chain.iter().any(|d| c.homes.contains(d))));
        some && x.imports().any(|i| home(x, i).is_some_and(|h| deeper(&h)) && i.names().any(|n| n.alias() == name))
    }
    /// What a name means that a file does not define: by imports, by files
    /// that share names with this one, then by globs. `chain` is what the name
    /// stands in, innermost first; an import holds only where it is written.
    fn scope_beyond(&self, f: u32, x: &Outline, name: &str, chain: &[u32]) -> Vec<Found> {
        let far = |i: Import| match home(x, i) { None => Some(chain.len()), Some(_) if chain.is_empty() => Some(0), Some(d) => chain.iter().position(|c| *c == d) };
        // Imports with how far away they are, the nearest first.
        let nearest = |want: &dyn Fn(Import) -> bool| {
            let mut v: Vec<(usize, usize)> = x.imports().enumerate().filter(|(_, i)| want(*i)).filter_map(|(k, i)| Some((far(i)?, k))).collect();
            v.sort_unstable();
            v
        };
        let mut out = first_of(&nearest(&|i| i.names().any(|n| n.is_known_as(name)) && !(i.specifier().is_empty() && i.mechanism() != ImportMechanism::Use)),
            |i| x.import(i).names().filter(|n| n.is_known_as(name)).flat_map(|n| self.imported(f, i, n.name(), &mut Seen::default())).collect());
        if out.is_empty() {
            let all = self.shared.names.get(&(self.shared.of[f as usize], h(name)));
            out.extend(all.into_iter().flatten().filter(|x| x.0 != f).map(|x| Found::Def(x.0, x.1)));
        }
        if out.is_empty() { out = first_of(&nearest(&|i| i.names().any(|n| n.is_all())), |i| self.by_glob(f, x, i, name)); }
        // An import by the name that the package has for itself.
        if out.is_empty() && self.held(f, NONE, PACKAGE).is_some() && !x.imports().any(|i| i.names().any(|n| n.is_known_as(name))) {
            let whole = nearest(&|i| i.names().any(|n| n.name() == "*" && !n.alias().is_empty()));
            if let Some((_, i)) = whole.into_iter().find(|(_, i)| self.target_files(f, *i).next().is_some_and(|t| t != f && self.held(t, NONE, PACKAGE) == Some(name))) { out.extend(self.targets(f, i)); }
        }
        if out.is_empty() && let Some(l) = self.files[f as usize].lang {
            for l in std::iter::once(l).chain(self.sees[l].iter().copied()) { out.extend(self.for_all.get(&(l, h(name))).into_iter().flatten().map(|x| Found::Def(x.0, x.1))); }
        }
        out.sort();
        out.dedup();
        out
    }
    /// What import `i`, `use a::*`, has of this name.
    fn by_glob(&self, f: u32, x: &Outline, i: usize, name: &str) -> Vec<Found> {
        self.targets(f, i).collect::<Vec<_>>().into_iter().flat_map(|t| match t {
            Found::Module(t) if t == f => vec![],
            Found::Module(t) => {
                let v = self.export(t, name, &mut Seen::default());
                if v.is_empty() || self.within_file(t, f) { v } else { self.offered(t, name, true, &mut Seen::default()) }
            }
            d => self.all_of(d, name, f, x.import(i).in_def(), false, &mut Seen::default()),
        }).collect()
    }
    /// Members of a type by name, preferring the same file, then directory.
    fn member(&self, owner: &str, name: &str, near: u32) -> Vec<(u32, u32)> {
        let Some(v) = self.members.get(&(h(owner), h(name))) else { return vec![] };
        let lang = self.files[near as usize].lang;
        let v: Vec<_> = v.iter().copied().filter(|x| self.files[x.0 as usize].lang == lang).collect();
        let pick = |ok: &dyn Fn(u32) -> bool| { let w: Vec<_> = v.iter().copied().filter(|x| ok(x.0)).collect(); (!w.is_empty()).then_some(w) };
        let dir = |f: u32| self.files[f as usize].path.rfind('/').map(|i| &self.files[f as usize].path[..i]);
        pick(&|f| f == near).or_else(|| pick(&|f| dir(f) == dir(near))).unwrap_or(v)
    }
    pub(crate) fn enclosing_type(&self, f: u32, in_def: u32) -> Option<(String, Option<u32>)> {
        let x = self.facts(f)?;
        let mut c = (in_def != NONE).then_some(in_def);
        while let Some(i) = c {
            let d = x.def(i);
            if let Some(o) = d.owner { return Some((o.to_string(), None)); }
            if d.kind.is_type() || d.kind == SymbolKind::Impl { return Some((d.name.to_string(), Some(i))); }
            c = d.parent;
        }
        None
    }
    /// `_PyFuture = Future`: a type under another name.
    pub(super) fn renamed(&self, v: &[Found], depth: u8) -> Option<Kind> {
        let mut v = v.to_vec();
        for _ in 0..3 {
            let (f, h) = v.iter().find_map(|x| match *x { Found::Def(f, d) if self.def(f, d).parent.is_none() => Some((f, self.held(f, NONE, self.def(f, d).name)?)), _ => None })?;
            if !h.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.')) { return None; }
            v = match h.rsplit_once('.') { Some((q, n)) => self.by_path(f, NONE, q, n, depth).unwrap_or_default(), None => self.scope(f, h, NONE) };
            if let Some(k) = self.a_type(&v) { return Some(k); }
        }
        None
    }
    pub(super) fn this_type(&self, f: u32, in_def: u32) -> Option<Kind> {
        let (name, def) = self.enclosing_type(f, in_def)?;
        match def {
            Some(d) if self.def(f, d).kind.is_type() => Some(Kind { file: f, def: d }),
            _ => self.a_type(&self.scope(f, &name, NONE)),
        }
    }
    /// The same type in other files of its package, of which each is read
    /// under a condition of its own: `//go:build linux`.
    pub(super) fn twins(&self, k: Kind) -> Vec<Kind> {
        let d = self.def(k.file, k.def);
        if d.parent.is_some() { return vec![]; }
        self.shared.names.get(&(self.shared.of[k.file as usize], h(d.name))).into_iter().flatten().filter(|x| x.0 != k.file).map(|x| Kind { file: x.0, def: x.1 })
            .filter(|t| { let t = self.def(t.file, t.def); t.kind.is_type() && t.parent.is_none() && t.name == d.name }).collect()
    }
    /// Code that is itself read under a condition means what stands beside it.
    fn beside(&self, f: u32, v: &mut Vec<Found>) {
        let of = |x: &Found| match *x { Found::Def(g, d) => { let q = self.def(g, d); Some((g, q.owner.map(str::to_string).or_else(|| q.parent.map(|p| self.def(g, p).name.to_string()))?, q.name.to_string())) } _ => None };
        let here: Vec<_> = v.iter().filter_map(of).filter(|x| x.0 == f).collect();
        if !here.is_empty() { v.retain(|x| of(x).is_none_or(|x| x.0 == f || self.shared.of[x.0 as usize] != self.shared.of[f as usize] || !here.iter().any(|y| (&y.1, &y.2) == (&x.1, &x.2)))); }
    }
    /// A member of the type or of its declared ancestors.
    pub(super) fn inherited(&self, k: Kind, name: &str, want: Want, depth: u8, skip_own: bool) -> Vec<(u32, u32)> {
        if !skip_own {
            let x = self.facts(k.file).unwrap();
            let mut v: Vec<(u32, u32)> = self.named(k.file, name).filter(|d| x.def(*d).parent == Some(k.def) && x.def(*d).kind != SymbolKind::Impl).map(|d| (k.file, d)).collect();
            v.extend_from_slice(self.owned(k, name));
            let fits = |x: &(u32, u32)| matches!(self.def(x.0, x.1).kind, SymbolKind::Method | SymbolKind::Function | SymbolKind::Constructor) == (want == Want::Call);
            if v.iter().any(fits) { v.retain(fits); }
            if !v.is_empty() { return v; }
        }
        if depth == 0 { return vec![]; }
        let order = if depth == 6 { self.semantics(k.file).ancestors } else { Ancestors::Deep };
        if order != Ancestors::Deep && self.heirs(k).len() > 1 {
            return self.heirs(k)[1..].iter().map(|b| self.inherited(*b, name, want, 0, false)).find(|v| !v.is_empty()).unwrap_or_default();
        }
        self.bases(k).iter().map(|b| self.inherited(*b, name, want, depth - 1, false)).find(|v| !v.is_empty()).unwrap_or_default()
    }

    /// A type and all its ancestors, in the order in which they are asked.
    fn heirs(&self, k: Kind) -> Vec<Kind> {
        if self.semantics(k.file).ancestors == Ancestors::Near {
            let (mut all, mut at) = (vec![k], 0);
            while at < all.len() && all.len() < 64 { for b in self.bases(all[at]) { if !all.contains(b) { all.push(*b); } } at += 1; }
            return all;
        }
        self.linear(k, 0)
    }
    fn linear(&self, k: Kind, depth: u8) -> Vec<Kind> {
        let bases = self.bases(k);
        if depth > 8 || bases.is_empty() { return vec![k]; }
        let mut lists: Vec<Vec<Kind>> = bases.iter().map(|b| self.linear(*b, depth + 1)).chain([bases.to_vec()]).collect();
        let mut out = vec![k];
        while out.len() < 64 {
            lists.retain(|l| !l.is_empty());
            // Where no order fits, the program does not run either.
            let Some(next) = lists.iter().map(|l| l[0]).find(|c| !lists.iter().any(|l| l[1..].contains(c))).or_else(|| lists.first().map(|l| l[0])) else { break };
            if !out.contains(&next) { out.push(next); }
            for l in &mut lists { l.retain(|x| *x != next); }
        }
        out
    }

    /// `x` has all facts of file `f`.
    pub fn resolve_ref(&self, f: u32, x: &FileFacts, r: &RefFact) -> (Vec<Found>, Confidence) {
        let (mut v, c) = self.resolve(f, r, x.name(r.name), (r.qualifier != NONE).then(|| x.name(r.qualifier)), 0);
        // `self.done()`, where `done` holds a function: that one, if it is known.
        if r.kind == RefKind::Call && r.qualifier != NONE && v.iter().any(|t| matches!(t, Found::Def(f, d) if self.def(*f, *d).kind == SymbolKind::Property)) && !self.semantics(f).parts_are_called {
            v = v.into_iter().map(|t| match t { Found::Def(f, d) if self.def(f, d).kind == SymbolKind::Property => self.run_by(f, d).unwrap_or(t), t => t }).collect();
        }
        // `Cup.open = open_it` does not use what it puts there.
        if r.kind == RefKind::Write && r.qualifier != NONE && v.iter().any(|t| matches!(t, Found::Def(f, d) if { let d = self.def(*f, *d); d.kind == SymbolKind::Function && d.parent.is_none() })) && !self.is_module(f, r, x) { v.clear(); }
        // A type and a function of one name: what is meant shows in the use.
        if v.len() > 1 && self.semantics(f).separate_names {
            let is_type = |t: &Found| match t { Found::Module(_) => true, Found::Def(f, d) => { let k = self.def(*f, *d).kind; k.is_type() || k == SymbolKind::Module } };
            let want = matches!(r.kind, RefKind::Type | RefKind::Extends | RefKind::Implements) || x.refs.iter().any(|q| q.qualifier != NONE && q.span.start == r.span.end + 2);
            if v.iter().any(|t| is_type(t) == want) { v.retain(|t| is_type(t) == want); }
        }
        let c = if c == Confidence::Scoped { self.trust(f, (r.in_def != NONE).then_some(r.in_def), &v) } else { c };
        (v, c)
    }
    /// Whether an expression starts with something that is not of this
    /// project, `strings` or `JSON`, and nothing of ours is handed to it.
    fn outside(&self, f: u32, in_def: u32, e: &str) -> bool {
        let root = &e[..e.find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$'))).unwrap_or(e.len())];
        if root.is_empty() || root == "this" || self.semantics(f).is_reserved(root) || e.contains(['[', '@', '=']) || !self.scope(f, root, in_def).is_empty() { return false; }
        let Some(x) = self.facts(f) else { return false };
        x.imports().enumerate().filter(|(_, i)| i.names().any(|n| n.is_known_as(root))).all(|(i, _)| self.files[f as usize].targets.get(i).is_some_and(|t| !t.is_empty() && t.iter().all(|t| matches!(t, ImportTarget::Package { .. }))))
    }
    fn resolve(&self, f: u32, r: &RefFact, name: &str, q: Option<&str>, depth: u8) -> (Vec<Found>, Confidence) {
        let Some(q) = q else {
            let mut v = self.scope(f, name, r.in_def);
            if self.semantics(f).separate_names { v.retain(|t| !self.is_macro(t)); }
            return (v, Confidence::Scoped);
        };
        if q == GIVEN { return (self.fixture(f, name, r.in_def), Confidence::Scoped); }
        if q == MACROS { return (self.macros(f, name, r.in_def), Confidence::Scoped); }
        let defs = |v: Vec<(u32, u32)>| v.into_iter().map(|(f, d)| Found::Def(f, d)).collect::<Vec<_>>();
        let want = if r.kind == RefKind::Call { Want::Call } else { Want::Value };
        let rules = self.semantics(f);
        let parent = rules.parent.contains(&q);
        if (q == "this" || parent || rules.is_receiver(q)) && let Some((o, _)) = self.enclosing_type(f, r.in_def) {
            let v = match self.this_type(f, r.in_def) { Some(k) => self.inherited(k, name, want, 6, parent), None => self.member(&o, name, f) };
            if !v.is_empty() || !rules.roots.contains(&q) && self.this_type(f, r.in_def).is_none() { return (defs(v), Confidence::Scoped); }
        }
        // A module that was promised, `(await p).greet()`, is that module.
        let q = q.strip_suffix('?').filter(|p| !p.is_empty()).and_then(|p| self.scope(f, p, r.in_def).iter().find_map(|x| match x { Found::Def(g, d) if *g == f => self.held(f, NONE, self.def(f, *d).name)?.strip_suffix('~').filter(|h| h.starts_with("import$")), _ => None })).unwrap_or(q);
        if q != "?" {
            let written = q.starts_with(':') || q.contains(['(', '[', '@', '?']);
            // `Color::Red.name()`: the variant has it, not its path.
            let value = q.rsplit_once("::").is_some_and(|x| x.1.starts_with(char::is_uppercase));
            if !written && let Some(v) = self.by_path(f, r.in_def, q, name, 1) && !(v.is_empty() && value) { return (v, Confidence::Scoped); }
            // The type of what stands before the name has it, or nobody here does.
            let t = self.value(At { file: f, def: r.in_def, made: &[] }, q, depth);
            let v: Vec<_> = self.members(&t, name, want, depth).into_iter().flat_map(|m| defs(m.2)).collect();
            if !v.is_empty() { let mut v = v; v.sort(); v.dedup(); if v.len() > 1 { self.beside(f, &mut v); } return (v, Confidence::Scoped); }
            match t {
                Ty::Row(_) | Ty::Fn(..) => return (vec![], Confidence::Scoped),
                Ty::Def(k, _) if matches!(self.def(k.file, k.def).kind, SymbolKind::Class | SymbolKind::Struct | SymbolKind::Enum) => return (vec![], Confidence::Scoped),
                // A type from outside this project may be a map as well.
                _ if rules.keys_are_values && q.starts_with(':') && r.kind == RefKind::Read => {
                    let v = self.scope(f, name, r.in_def);
                    // Of a type from outside only parts that are public can be set,
                    // and these are written with a capital.
                    let sure = matches!(t, Ty::Def(..)) || matches!(t, Ty::Lib(..)) && !name.starts_with(char::is_uppercase);
                    return (v, if sure { Confidence::Scoped } else { Confidence::Heuristic });
                }
                Ty::Lib(..) => return (vec![], Confidence::Scoped),
                _ if value && !written || self.outside(f, r.in_def, q) => return (vec![], Confidence::Scoped),
                _ => {}
            }
        }
        // Unknown receiver: guess only from a distinctive method name.
        if r.kind == RefKind::Call && !self.libraries.iter().any(|l| l.is_common(name)) && let Some(v) = self.methods.get(&h(name)) {
            let lang = self.files[f as usize].lang;
            let v: Vec<_> = v.iter().copied().filter(|x| self.files[x.0 as usize].lang == lang).take(self.guesses + 1).collect();
            if v.len() <= self.guesses { return (defs(v), Confidence::Heuristic); }
        }
        (vec![], Confidence::Heuristic)
    }
    /// The function or class that a part is given: `self.make = Box`.
    fn run_by(&self, f: u32, d: u32) -> Option<Found> {
        let x = self.def(f, d);
        let of = match x.owner { Some(_) => self.this_type(f, d)?, None => Kind { file: f, def: x.parent? } };
        let h = self.held(of.file, of.def, x.name).filter(|h| h.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.')))?;
        if let Some(own) = h.strip_prefix("this.") {
            let (f, d) = *self.inherited(of, own, Want::Call, 6, false).first()?;
            return Some(Found::Def(f, d)).filter(|_| self.def(f, d).kind.is_callable());
        }
        let v = match h.rsplit_once('.') { Some((q, n)) => self.by_path(f, NONE, q, n, 1).unwrap_or_default(), None => self.scope(f, h, NONE) };
        v.into_iter().find(|t| matches!(t, Found::Def(f, d) if { let k = self.def(*f, *d).kind; k.is_callable() || k.is_type() }))
    }
    /// `kit.greet = other`, where `kit` is a module.
    fn is_module(&self, f: u32, r: &RefFact, x: &FileFacts) -> bool { let q = x.name(r.qualifier); !q.contains(['.', ':']) && matches!(self.scope(f, q, r.in_def)[..], [Found::Module(_)]) }
    fn is_macro(&self, t: &Found) -> bool { matches!(t, Found::Def(f, d) if self.def(*f, *d).kind == SymbolKind::Macro) }
    /// The function whose result a test runner passes to the parameter `name`
    /// of `to`: the nearest, which is never `to` itself.
    fn fixture(&self, f: u32, name: &str, to: u32) -> Vec<Found> {
        let file = &self.files[f as usize];
        let Some(l) = file.lang else { return vec![] };
        let key = format!("{GIVEN}{name}");
        let class = (to != NONE).then(|| self.def(f, to).parent).flatten();
        let near = self.resolvers[l].fixtures(&file.path).into_iter().filter_map(|p| self.index.get(&p).copied());
        for g in std::iter::once(f).chain(near) {
            let made = |g: u32, by: &str| self.named(g, by).filter(|d| (g, *d) != (f, to) && self.def(g, *d).kind.is_callable()).filter(|d| { let p = self.def(g, *d).parent; p.is_none() || g == f && p == class }).max_by_key(|d| self.def(g, *d).parent.is_some()).map(|d| Found::Def(g, d));
            if let Some(d) = self.held(g, NONE, &key).and_then(|by| made(g, by)) { return vec![d]; }
            // `from .fixtures import client`.
            let other = self.scope(g, name, NONE).into_iter().find(|t| matches!(t, Found::Def(h, d) if *h != g && self.held(*h, NONE, &key) == Some(self.def(*h, *d).name)));
            if let Some(d) = other { return vec![d]; }
        }
        vec![]
    }
    /// What `name!` means. A macro is known by its path, or by its name alone
    /// to what follows it: the modules after it, those in them, and what
    /// follows a module that says to pass its macros on.
    fn macros(&self, f: u32, name: &str, in_def: u32) -> Vec<Found> {
        let mut v = self.scope(f, name, in_def);
        v.retain(|t| self.is_macro(t));
        let mut at = Some(f);
        for _ in 0..64 {
            let Some(g) = at.filter(|_| v.is_empty()) else { break };
            self.passed_on(g, name, &mut v, 0);
            at = self.declared.get(&g).copied();
        }
        v
    }
    fn passed_on(&self, f: u32, name: &str, out: &mut Vec<Found>, depth: u8) {
        out.extend(self.named(f, name).map(|d| Found::Def(f, d)).filter(|t| self.is_macro(t)));
        let Some(x) = self.facts(f).filter(|_| out.is_empty() && depth < 16) else { return };
        for (i, _) in x.imports().enumerate().filter(|(_, i)| i.mechanism() == ImportMechanism::Mod && i.names().any(|n| n.name() == MACROS)) {
            for t in self.target_files(f, i) { self.passed_on(t, name, out, depth + 1); }
        }
    }
    /// What `q.name` or `q::name` means where `q` names modules, types and
    /// constants. None if that is not to be told this way.
    pub(super) fn by_path(&self, f: u32, in_def: u32, q: &str, name: &str, depth: u8) -> Option<Vec<Found>> {
        let x = self.facts(f)?;
        let segs: Vec<&str> = q.split(['.', ':']).filter(|s| !s.is_empty()).collect();
        let first = segs.first()?;
        let rules = self.semantics(f);
        let mut cur = if rules.roots.contains(first) { vec![] } else { self.scope(f, first, in_def) };
        let mut rest = &segs[1..];
        // Dotted module names bind whole (`import a.b` then `a.b.c()`).
        if cur.is_empty() && segs.len() > 1 { cur = self.scope(f, q, in_def); if !cur.is_empty() { rest = &[]; } }
        let v = self.descend(cur, rest, name, depth, &mut Seen::default());
        if !v.is_empty() { return Some(v); }
        // `import a.b`: `a.b` is one name.
        if !q.contains(':') && x.imports().any(|i| i.names().any(|n| n.alias().strip_prefix(q).and_then(|r| r.strip_prefix('.')) == Some(name))) { return Some(self.scope(f, &format!("{q}.{name}"), in_def)); }
        if rules.separator != "::" || !q.contains("::") && q.contains('.') { return None; }
        if rules.class.contains(first) { return None; }
        // `f64::from_key(x)` by an `impl Key for f64`.
        if segs.len() == 1 { let v = self.member(first, name, f); if !v.is_empty() { return Some(v.into_iter().map(|(f, d)| Found::Def(f, d)).collect()); } }
        let l = self.files[f as usize].lang?;
        let imp = ImportFact { specifier: self.resolvers[l].from_top(q, &nesting(x, (in_def != NONE).then_some(in_def))), mechanism: ImportMechanism::Use, names: vec![], span: Span { start: 0, end: 0 }, in_def: None, exported: false, public: false, hidden: false };
        let view = View { facts: &[], index: &self.index, root: &self.root, paths: &self.paths, read: Default::default() };
        for t in self.resolvers[l].resolve(&self.files[f as usize].path, &imp, &view) {
            if let ImportTarget::Within { file, path } = &t {
                let Some(i) = self.index.get(file) else { continue };
                let v = self.descend(self.follow(*i, path), &[], name, depth, &mut Seen::default());
                if !v.is_empty() { return Some(v); }
                continue;
            }
            let ImportTarget::File(p) = t else { return Some(vec![]) };
            let Some(t) = self.index.get(&p).copied() else { continue };
            let last = segs[segs.len() - 1];
            let v = if last.starts_with(char::is_uppercase) { let t = self.export(t, last, &mut Seen::default()); self.descend(t, &[], name, depth, &mut Seen::default()) } else { self.export(t, name, &mut Seen::default()) };
            if !v.is_empty() { return Some(v); }
        }
        q.contains("::").then(Vec::new)
    }
    /// From things to what they contain, step by step. `depth` says how many
    /// questions about types this one is part of.
    fn descend(&self, mut cur: Vec<Found>, rest: &[&str], name: &str, depth: u8, seen: &mut Seen) -> Vec<Found> {
        for s in rest.iter().copied().chain([name]) {
            let mut next = Vec::new();
            for c in cur {
                match c {
                    Found::Module(m) => next.extend(self.export(m, s, &mut Seen::default())),
                    Found::Def(f, d) => {
                        let x = self.facts(f).unwrap();
                        let k = x.def(d).kind;
                        if k == SymbolKind::Module { next.extend(self.inside(f, d, s, false, seen)); }
                        else if k.is_type() { next.extend(self.inherited(Kind { file: f, def: d }, s, Want::Call, 6, false).into_iter().map(|(f, d)| Found::Def(f, d))); }
                        // What a constant is said to be tells more than what is in it.
                        else if let Some(t) = self.held(f, x.def(d).parent.unwrap_or(NONE), x.def(d).name).filter(|h| h.starts_with(':') && !h.starts_with(":{")) {
                            let t = self.value(At { file: f, def: x.def(d).parent.unwrap_or(NONE), made: &[] }, t, depth);
                            next.extend(self.members(&t, s, Want::Value, depth).into_iter().flat_map(|m| m.2).map(|(f, d)| Found::Def(f, d)));
                        }
                        // Only methods written in this namespace-like constant.
                        else {
                            let of = x.def(d);
                            let from = next.len();
                            next.extend(self.named(f, s).filter(|c| { let c = x.def(*c); c.parent == Some(d) || c.owner == Some(of.name) && c.parent == of.parent }).map(|c| Found::Def(f, c)));
                            // `const tools = all;`, which stands for a module.
                            if next.len() == from && depth < self.deep && let Some(h) = self.held(f, of.parent.unwrap_or(NONE), of.name).filter(|h| *h != of.name && h.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '.'))) {
                                let v = match h.rsplit_once('.') { Some((q, n)) => self.by_path(f, NONE, q, n, depth + 1).unwrap_or_default(), None => self.scope(f, h, NONE) };
                                if v.iter().all(|v| matches!(v, Found::Module(_))) { next.extend(self.descend(v, &[], s, depth + 1, seen)); }
                            }
                        }
                    }
                }
            }
            next.sort();
            next.dedup();
            cur = next;
        }
        cur
    }

    /// True for files that share a namespace with others (Go packages).
    pub fn has_scope(&self, f: u32) -> bool { self.shared.of[f as usize] != NONE }
    pub fn lookup(&self, f: u32, name: &str) -> Vec<Found> { self.scope(f, name, NONE) }
    /// The rules of the language that a file is written in.
    pub fn semantics(&self, f: u32) -> &'static Semantics { self.files[f as usize].lang.and_then(|l| self.semantics.get(l)).copied().unwrap_or(&Semantics::DEFAULT) }
    pub fn import_name(&self, f: u32, i: usize, name: &str) -> Vec<Found> { self.imported(f, i, name, &mut Seen::default()) }

    /// Files whose rows may differ from `old`. A reference can only change
    /// meaning if it mentions a definition that came, went or changed.
    pub fn dirty(&self, old: &Project, changed: &[String], removed: &[String]) -> Vec<usize> {
        let all = || (0..self.files.len()).collect();
        let mut names: FxHashSet<String> = FxHashSet::default();
        let mut ch: FxHashSet<usize> = FxHashSet::default();
        let mut led: FxHashSet<String> = FxHashSet::default();
        let none = Outline::of(&FileFacts::default());
        for p in changed.iter().chain(removed) {
            let (a, b) = (old.file(p), self.file(p));
            if let Some(i) = self.index.get(p) { ch.insert(*i as usize); }
            // Views link by moniker: it matters where each one leads now.
            for v in [a, b].iter().flatten().flat_map(|f| &f.views) {
                for o in v.occurrences.iter().filter(|o| o.is_definition) {
                    let m = v.monikers[o.moniker as usize].as_str();
                    if old.moniker(m) != self.moniker(m) { led.insert(m.to_string()); }
                }
            }
            if a.is_none() || b.is_none() {
                // Module paths may name the file itself (`crate::shapes`).
                names.extend(p.split('/').map(|s| s.split('.').next().unwrap_or(s).to_string()));
            }
            // What a type is made for counts too: `Store<T>`.
            let made = |d: &Def| crate::facts::made_for(d.signature, d.name).filter(|_| d.kind.is_type()).map_or(0, h);
            let sig = |f: Option<&File>| -> FxHashSet<(NodeId, String, bool, u64)> {
                f.iter().filter_map(|f| Some((f, f.facts.as_ref()?))).flat_map(|(f, x)| x.defs().zip(f.ids.iter())).map(|((_, d), i)| (*i, d.name.to_string(), d.signature.starts_with("export default"), made(&d) ^ d.hidden as u64)).collect()
            };
            // What was only seen here may be for all now.
            let shown = |p: &Project, f: Option<&File>| f.and_then(|f| p.file_index(&f.path)).map(|i| p.made_for_all(i).0.into_iter().map(|d| p.def(i, d).name.to_string()).collect::<FxHashSet<_>>()).unwrap_or_default();
            names.extend(shown(old, a).symmetric_difference(&shown(self, b)).cloned());
            let (x, y) = (sig(a), sig(b));
            for (_, n, d, _) in x.symmetric_difference(&y) {
                names.insert(n.clone());
                if *d || n == "default" { names.insert("default".into()); }
            }
            let facts = |f: Option<&'_ File>| f.and_then(|f| f.facts.clone());
            let (fa, fb) = (facts(a), facts(b));
            let (fa, fb) = (fa.as_deref().unwrap_or(&none), fb.as_deref().unwrap_or(&none));
            let exports = |x: &Outline| x.imports().filter(|i| i.exported()).map(|i| i.fact()).map(|i| (i.specifier, i.names, i.hidden)).collect::<Vec<_>>();
            let (ea, eb) = (exports(fa), exports(fb));
            for (_, n, _) in ea.iter().filter(|e| !eb.contains(e)).chain(eb.iter().filter(|e| !ea.contains(e))) {
                // `export *` passes on names that are written nowhere here.
                if n.iter().any(|n| n.name == "*") { return all(); }
                names.extend(n.iter().flat_map(|n| [n.name.clone(), n.alias.clone()]));
            }
            let held = |f: Option<&File>| f.iter().filter_map(|f| Some((f, f.facts.as_ref()?))).flat_map(|(f, x)| x.holds().map(|h| (f.ids.get(h.of as usize).copied(), told(x, h).to_string(), steady(h.holds, x)))).collect::<FxHashSet<_>>();
            for (_, n, is) in held(a).symmetric_difference(&held(b)) { names.extend(n.rsplit_once('.').map(|x| x.1.to_string())); names.extend(n.strip_prefix(GIVEN).map(String::from)); names.insert(if n == PACKAGE { is.clone() } else { n.clone() }); }
        }
        // Members and ancestors may now belong to another type of that name.
        let same = self.files.len() == old.files.len() && self.files.iter().zip(&old.files).all(|(a, b)| a.path == b.path);
        let still = |f: u32| same && !ch.contains(&(f as usize));
        let owners = |p: &Project, o: &Project| {
            // Between files that stayed as they are, numbers tell enough.
            let fresh = |k: &Kind, all: &[(u32, u32)], was: &[(u32, u32)]| !(still(k.file) && all == was && all.iter().all(|x| still(x.0)));
            let id = |k: &Kind| p.files[k.file as usize].ids[k.def as usize];
            let at = |f: u32, d: u32| id(&Kind { file: f, def: d });
            let mut v: FxHashMap<(NodeId, NodeId), (u32, u32)> = FxHashMap::default();
            for (k, all) in p.holders.iter().filter(|(k, all)| fresh(k, all, o.holders(**k))) { for (f, d) in all { v.insert((id(k), at(*f, *d)), (*f, *d)); } }
            for ((k, _), all) in p.owned.iter().filter(|(k, all)| fresh(&k.0, all, o.owned.get(*k).map_or(&[], |v| v))) { for (f, d) in all.iter().filter(|x| p.def(x.0, x.1).parent.is_none()) { v.insert((id(k), at(*f, *d)), (*f, *d)); } }
            for (k, all) in p.bases.iter().filter(|(k, all)| !(still(k.file) && all.as_slice() == o.bases(**k) && all.iter().all(|b| still(b.file)))) { for b in all { v.insert((id(b), id(k)), (k.file, k.def)); } }
            v
        };
        let (was, is) = rayon::join(|| owners(old, self), || owners(self, old));
        for (p, a, b) in [(old, &was, &is), (self, &is, &was)] {
            for (f, d) in a.iter().filter(|x| !b.contains_key(x.0)).map(|x| *x.1) {
                let x = p.files[f as usize].facts.as_ref().unwrap();
                names.insert(x.def(d).name.to_string());
                if x.def(d).kind == SymbolKind::Impl { names.extend(x.defs().filter(|m| m.1.parent == Some(d)).map(|m| m.1.name.to_string())); }
            }
        }
        let place = |p: &Project, v: &[Found]| v.iter().map(|x| p.found_id(*x)).collect::<Vec<_>>();
        let moved: FxHashSet<(&str, &[String])> = self.within.iter().filter(|((i, path), v)| {
            let before = old.index.get(&self.files[*i as usize].path).and_then(|i| old.within.get(&(*i, path.clone())));
            before.is_none_or(|b| place(old, b) != place(self, v))
        }).map(|((i, path), _)| (self.files[*i as usize].path.as_str(), path.as_slice())).collect();
        // A type whose ancestor changed may offer different members.
        // Mostly the first look finds none, so look again rather than keep a list
        // of everything.
        let before = changed.iter().chain(removed).filter_map(|p| old.file(p));
        let all_facts: Vec<&Outline> = self.files.iter().chain(before).filter_map(|f| f.facts.as_deref()).collect();
        let mut new = names.clone();
        while !new.is_empty() {
            let next: Vec<&str> = all_facts.par_iter().flat_map_iter(|x| {
                let heirs = x.bases().filter(|b| new.contains(b.name)).map(|b| x.def(b.of).name);
                // What holds something of a type, or is made by it, is no other now.
                heirs.chain(x.holds().filter(|t| words(t.holds).any(|w| new.contains(w))).map(|t| told(x, t)))
            }).collect();
            new = next.into_iter().filter(|n| names.insert(n.to_string())).map(String::from).collect();
        }
        let hashes: FxHashSet<u32> = names.iter().map(|n| said(n)).collect();
        (0..self.files.len()).into_par_iter().filter(|i| {
            let f = &self.files[*i];
            if ch.contains(i) { return true; }
            let Some(x) = &f.facts else { return false };
            if !led.is_empty() && f.views.iter().any(|v| v.monikers.iter().any(|m| led.contains(m))) { return true; }
            // The same import may now lead elsewhere.
            if old.file(&f.path).is_none_or(|o| o.targets != f.targets) { return true; }
            if !moved.is_empty() && f.targets.iter().flatten().any(|t| matches!(t, ImportTarget::Within { file, path } if moved.contains(&(file.as_str(), path.as_slice())))) { return true; }
            !names.is_empty() && (x.says_any(&hashes)
                || x.imports().any(|m| m.names().any(|n| names.contains(n.name()) || names.contains(n.alias())) || names.contains(m.specifier()) || m.specifier().split([':', '.', '/']).any(|s| names.contains(s))))
        }).collect()
    }
}
impl File {
    pub fn def_at(&self, name_span: &Span) -> Option<NodeId> {
        let f = self.facts.as_ref()?;
        f.defs().find(|d| d.1.name_span == *name_span).map(|d| self.ids[d.0 as usize])
    }
}

/// `{7}` names a definition by its number, which moves when others come.
fn steady(e: &str, f: &Outline) -> String {
    let mut out = String::with_capacity(e.len());
    let mut rest = e;
    while let Some((a, b)) = rest.split_once('{') {
        let (n, b) = b.split_once('}').unwrap_or((b, ""));
        out += a;
        out += &format!("{{{}}}", n.parse::<u32>().ok().filter(|n| (*n as usize) < f.len()).map_or(n.to_string(), |n| f.qualified_name(n)));
        rest = b;
    }
    out + rest
}
/// The name under which others ask for it.
fn told<'a>(x: &'a Outline, h: Hold<'a>) -> &'a str { if !h.name.is_empty() && !(h.name.starts_with(HERITAGE) && h.of != NONE) { h.name } else if h.of == NONE { "" } else { x.def(h.of).name } }

