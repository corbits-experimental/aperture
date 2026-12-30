//! What Aperture knows, as words and relations. The rest of this crate does
//! not know that any of these exist. Each [`Supplier`] brings words together
//! with the relations behind them; another crate can bring more.
//!
//! A file stands for the code outside its functions, so it can call but not
//! be called.

mod code;
mod coverage;
pub mod declared;
pub mod derived;
pub mod project;
pub mod registry;
mod graph;
pub mod history;
mod live;
mod checkpoint;
mod incremental;
mod entities;
mod schema;
mod records;

pub use aperture_core::around::{Around, callable, is_type};
pub use live::{Linked, Told};

use crate::world::{Thing, World};
use crate::relation::{Database, Relation, Take, Val};
use crate::words::{Type, Words};
use aperture_core::Abilities;
use aperture_core::unlinked::Unlinked;
use aperture_model::*;
use aperture_module_api::*;
use rustc_hash::FxHashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};

/// Brings words, and the relations that they speak of.
pub trait Supplier: Send + Sync {
    /// Complete snapshot relations whose semantic inputs can be compared across revisions.
    fn reproducible(&self, _relation: &str) -> bool { false }
    fn import_filter(&self, _relation:&str)->Option<ImportFilter>{None}
    /// All inputs are fixed for the lifetime of one graph epoch.
    fn graph_local(&self, relation:&str)->bool {self.import_filter(relation).is_some()}
    fn current_only(&self, _relation: &str) -> Option<String> { None }
    fn words(&self) -> Words;
    fn relations<'a>(&self, s: &'a Setting<'a>, db: &mut Database<'a>);
}
/// All that is built in.
pub fn suppliers() -> Vec<Arc<dyn Supplier>> { vec![Arc::new(graph::Symbols), Arc::new(graph::Links), Arc::new(code::Syntax), Arc::new(history::History), Arc::new(history::Risk), Arc::new(coverage::Coverage)] }
pub fn words(all: &[Arc<dyn Supplier>]) -> Words { let mut w = Words::default(); for s in all { w.add(s.words()); } w }

/// Something that is not in the code graph, such as a commit or a loop.
#[derive(Clone, Debug)]
pub struct Made { pub sort: Type, pub label: String, pub key: String,
    /// The file it is in, as a position in the graph, and where.
    pub at: Option<(u32, Span, u32)> }
#[derive(Default)]
struct Book { all: Vec<Made>, /// Those whose label is worked out when somebody asks for it.
    later: FxHashMap<u32, (u32, Span, Arc<str>)>, by: FxHashMap<(Type, String), u32>, in_file: FxHashMap<u32, Vec<u32>> }

/// Where code of an older version is now, by path and name.
#[derive(Default)]
pub struct Renames { pub symbols: FxHashMap<(String, String), (String, String, String)>, pub files: FxHashMap<String, (String, String)> }
impl Renames {
    /// From `rev` to the project as it is.
    pub fn since(cx: &AnalysisContext, rev: &str) -> Result<Renames> {
        let (g, c) = (cx.graph()?, (cx.changes)(rev, None)?);
        let mut out = Renames::default();
        for f in &c.files {
            let Some(old) = &f.old_path else { continue };
            for (_, n) in g.in_file(&f.path) {
                if n.kind == NodeKind::File { out.files.insert(old.clone(), (f.path.clone(), n.id.to_string())); }
                if n.kind == NodeKind::Symbol { out.symbols.insert((old.clone(), n.qname().into()), (f.path.clone(), n.qname().into(), n.id.to_string())); }
            }
        }
        for s in &c.symbols {
            if s.old_path.is_none() && s.old_name.is_none() { continue; }
            if let Some(id) = s.id { out.symbols.insert((s.old_path.clone().unwrap_or_else(|| s.path.clone()), s.old_name.clone().unwrap_or_else(|| s.name.clone())), (s.path.clone(), s.name.clone(), id.to_string())); }
        }
        Ok(out)
    }
}

/// One version of a project, and what suppliers share while they describe
/// it. Things are numbers: positions in the graph, then whatever was made.
pub struct Setting<'a> { pub cx: &'a AnalysisContext<'a>, pub graph: Arc<CodeGraph>, pub around: Arc<Around>, pub commits: usize, pub now: i64,
    /// Is this the project as it is now, with its past?
    pub history: bool, old: bool,
    /// Does a use that could not be linked count for all that has its name?
    pub by_name: bool,
    /// What whoever reads the answer should know.
    proofs: Mutex<FxHashMap<u32,Arc<records::Proof>>>,
    projections: Mutex<FxHashMap<&'static str, SharedRows>>,
    notes: Mutex<std::collections::BTreeSet<String>>, book: Mutex<Book>, ends: Mutex<FxHashMap<u32, Arc<[(u32, u32)]>>>, texts: Mutex<FxHashMap<u32, Option<Arc<str>>>>, unlinked: OnceLock<Arc<Unlinked>> }
impl<'a> Setting<'a> {
    fn materialize(&self) -> bool { self.cx.params.0.get("materialize").and_then(|v| v.as_bool()) != Some(false) }
    pub fn new(cx: &'a AnalysisContext<'a>, commits: usize, now: i64, history: bool) -> Result<Self> { let graph = cx.graph()?; Ok(Setting { cx, around: cx.around()?, graph, commits, now, history: history && cx.vcs.is_some(), old: !history, by_name: true, proofs: Default::default(), projections: Default::default(), notes: Default::default(), book: Default::default(), ends: Default::default(), texts: Default::default(), unlinked: OnceLock::new() }) }
    /// Uses that lead nowhere for certain.
    pub(crate) fn unlinked(&self) -> &Unlinked {
        self.unlinked.get_or_init(|| {
            let all = self.cx.unlinked().unwrap_or_else(|_| Arc::new(Unlinked::new(&self.graph, self.cx.files, &self.around)));
            if self.by_name { all } else { Arc::new(all.without_names()) }
        })
    }
    pub fn note(&self, n: String) { self.notes.lock().unwrap().insert(n); }
    pub fn database(&'a self, all: &[Arc<dyn Supplier>]) -> Database<'a> { let mut db = Database::default(); db.limits = self.cx.config.limits.clone(); db.progress = self.cx.progress.clone(); for s in all { s.relations(self, &mut db); } db }
    /// The number of this thing, which `key` tells from others of its sort.
    pub fn make(&self, sort: Type, key: &str, label: &str, at: Option<(u32, Span, u32)>) -> u32 {
        let mut b = self.book.lock().unwrap();
        if let Some(i) = b.by.get(&(sort, key.to_string())) { return *i; }
        let i = (self.graph.len() + b.all.len()) as u32;
        b.all.push(Made { sort, label: label.into(), key: key.into(), at });
        b.by.insert((sort, key.into()), i);
        if let Some(a) = at { b.in_file.entry(a.0).or_default().push(i); }
        i
    }
    /// The numbers of new steps, of which there can be very many and few are
    /// shown: each is labelled by its code, once it is asked for. The text is
    /// the one that the step was found in; the file may be another by now.
    pub fn make_step(&self, sort: Type, code: Option<(u32, Span, Arc<str>)>) -> u32 {
        let mut b = self.book.lock().unwrap();
        let i = (self.graph.len() + b.all.len()) as u32;
        b.all.push(Made { sort, label: String::new(), key: String::new(), at: None });
        if let Some(c) = code { b.later.insert(i, c); }
        i
    }
    /// Several places in one file, with their first lines as labels.
    pub fn places(&self, sort: Type, file: u32, src: &str, spans: &[Span]) -> Vec<u32> {
        let starts = line_starts(src);
        spans.iter().map(|s| {
            let text = src.get(s.start as usize..s.end as usize).unwrap_or("");
            let first = text.lines().next().unwrap_or("").trim();
            let short: String = first.chars().take(80).collect();
            let label = if short.len() < text.trim().len() { format!("{short}…") } else { short };
            self.make(sort, &format!("{file} {} {}", s.start, s.end), &label, Some((file, *s, line_of(&starts, s.start))))
        }).collect()
    }
pub fn made(&self, i: u32) -> Option<Made> {
        let (mut m, later) = { let b = self.book.lock().unwrap(); (b.all.get((i as usize).checked_sub(self.graph.len())?)?.clone(), b.later.get(&i).cloned()) };
        // The number tells it from others.
        if m.key.is_empty() { m.key = i.to_string(); }
        if let Some((file, span, src)) = later { m.label = shorten(&self.node(file)?.path(), &src, span, src.as_bytes()[..span.start as usize].iter().filter(|b| **b == b'\n').count() + 1); }
        Some(m)
    }
    /// Everything made so far that is in this file.
    pub fn made_in(&self, file: u32) -> Vec<(u32, Span)> { let b = self.book.lock().unwrap(); b.in_file.get(&file).into_iter().flatten().map(|i| (*i, b.all[*i as usize - self.graph.len()].at.unwrap().1)).collect() }
    pub fn node(&self, i: u32) -> Option<Node<'_>> { self.graph.is(i as usize).then(|| self.graph.at(i as usize)) }
    /// Everything in the graph that is written in this file, and the file.
    pub fn nodes_in(&self, file: u32) -> impl Iterator<Item = u32> + '_ { self.node(file).into_iter().flat_map(|f| self.graph.in_file(f.path())).map(|n| n.0 as u32) }
    /// Links from names that end here.
    pub fn uses_ending(&self, file: u32, end: u32) -> Vec<Edge<'_>> {
        let all = self.ends.lock().unwrap().entry(file).or_insert_with(|| {
            let mut v: Vec<(u32, u32)> = self.node(file).into_iter().flat_map(|f| self.graph.written_in(f.path())).filter(|e| e.best()).map(|e| (e.end, e.number())).collect();
            v.sort_unstable();
            v.into()
        }).clone();
        all[all.partition_point(|x| x.0 < end)..].iter().take_while(|x| x.0 == end).map(|x| self.graph.edge(x.1)).collect()
    }
    /// File and extent of a place or a node.
    pub fn at(&self, i: u32) -> Option<(u32, Span)> {
        match self.node(i) { Some(n) => Some((self.around.file(&n.path())?, if n.kind == NodeKind::File { Span { start: 0, end: u32::MAX } } else { Span { start: n.start, end: n.end } })), None => self.made(i)?.at.map(|a| (a.0, a.1)) }
    }
    pub fn source(&self, file: u32) -> Option<Arc<str>> { let n = self.node(file)?; self.texts.lock().unwrap().entry(file).or_insert_with(|| self.cx.files.source(&n.path()).map(Into::into)).clone() }
}
/// A database, and names for what is in it.
pub struct Shown<'a> { pub setting: &'a Setting<'a>, pub db: Database<'a>, /// For an older version: what its code is now.
    pub renamed: Option<Arc<Renames>> }
impl World for Shown<'_> {
    fn db(&self) -> &Database<'_> { &self.db }
    fn notes(&self) -> Vec<String> { self.setting.notes.lock().unwrap().iter().cloned().collect() }
    fn known(&self, property: &str) -> Vec<&'static str> {
        match property {
            "kind" => SymbolKind::ALL.iter().map(|k| k.as_str()).chain(["file", "directory", "comment"]).collect(),
            "language" => self.setting.cx.files.languages(),
            _ => vec![],
        }
    }
    fn thing(&self, i: u32) -> Thing {
        let s = self.setting;
        if let Some(n) = s.node(i) {
            let label = if n.kind == NodeKind::File { n.path().to_string() } else if n.kind == NodeKind::Comment { n.text().lines().next().unwrap_or("").trim().chars().take(100).collect() } else if n.qname().is_empty() { n.name().to_string() } else { n.qname().to_string() };
            return Thing { label, place: if n.kind == NodeKind::File || n.path().is_empty() { n.path().to_string() } else { format!("{}:{}", n.path(), n.line) }, key: self.renamed.as_ref().and_then(|r| if n.kind == NodeKind::File { r.files.get(n.path()).map(|x| x.1.clone()) } else { r.symbols.get(&(n.path().to_string(), n.qname().to_string())).map(|x| x.2.clone()) }).unwrap_or_else(|| n.id.to_string()) };
        }
        let Some(m) = s.made(i) else { return Thing::default() };
        let Some((f, span, line)) = m.at else { return Thing { label: m.label, place: String::new(), key: format!("{} {}", m.sort, m.key) } };
        let path = &s.graph.at(f as usize).path();
        // A line number would make every place below an edit look new.
        let near = s.around.of(path, span).map_or(String::new(), |o| s.graph.at(o as usize).qname().to_string());
        let (mut there, mut near) = (path.to_string(), near);
        if let Some(r) = &self.renamed { if let Some(x) = r.symbols.get(&(there.clone(), near.clone())) { (there, near) = (x.0.clone(), x.1.clone()); } else if let Some(x) = r.files.get(&there) { there = x.0.clone(); } }
        Thing { place: format!("{path}:{line}"), key: format!("{} {there} {near} {}", m.sort, m.label), label: m.label }
    }
}

/// Some code in a few words, and where it is.
pub fn shorten(path: &str, src: &str, s: Span, line: usize) -> String {
    let t = s.text(src).split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = t.chars().take(40).collect();
    format!("{short}{} ({path}:{line})", if short.len() < t.len() { "…" } else { "" })
}
/// Rows kept in memory, found by any one known thing.
struct Rows { all: Vec<(Vec<Val>, bool)>, by: Vec<OnceLock<FxHashMap<Val, Vec<u32>>>> }
impl Rows {
    fn new(all: Vec<(Vec<Val>, bool)>, columns: usize) -> Rows { Rows { all, by: (0..columns).map(|_| OnceLock::new()).collect() } }
    fn by(&self, c: usize) -> &FxHashMap<Val, Vec<u32>> {
        self.by[c].get_or_init(|| { let mut m: FxHashMap<Val, Vec<u32>> = FxHashMap::default(); for (i, (r, _)) in self.all.iter().enumerate() { m.entry(r[c].clone()).or_default().push(i as u32); } m })
    }
    fn cost(&self, known: &[bool]) -> f64 {
        let n = self.all.len() as f64;
        known.iter().enumerate().filter(|k| *k.1).map(|(c, _)| self.by[c].get().map_or_else(|| n.sqrt(), |by| n / by.len().max(1) as f64)).fold(n, f64::min)
    }
    fn take(&self, known: &[Option<Val>], take: Take) {
        let fits = |r: &[Val]| known.iter().zip(r).all(|(k, v)| k.as_ref().is_none_or(|k| k == v));
        let none = vec![];
        let few = known.iter().enumerate().filter_map(|(c, k)| Some(self.by(c).get(k.as_ref()?).unwrap_or(&none))).min_by_key(|v| v.len());
        match few {
            Some(v) => for i in v { let (r, s) = &self.all[*i as usize]; if fits(r) { take(r, *s); } },
            None => for (r, s) in &self.all { take(r, *s); },
        }
    }
}
/// Facts, each with whether it is certain.
pub type Facts = Vec<(Vec<Val>, bool)>;
/// A prepared table may index stable entities or ordinary query-local rows.
/// The setting is supplied only while reading, never retained by an index.
trait RowIndex: Send+Sync {
    fn len(&self)->usize;
    fn owners(&self)->Option<usize>{None}
    fn cost(&self, known:&[bool])->f64;
    fn read(&self, setting:Option<&Setting>, known:&[Option<Val>], take:Take)->Result<()>;
}
impl RowIndex for Rows {
    fn len(&self)->usize {self.all.len()}
    fn cost(&self, known:&[bool])->f64{self.cost(known)}
    fn read(&self,_:Option<&Setting>,known:&[Option<Val>],take:Take)->Result<()>{self.take(known,take);Ok(())}
}
type IndexRows=Arc<dyn RowIndex>;
type SharedRows = Arc<OnceLock<std::result::Result<IndexRows, String>>>;
type Make<'a> = Box<dyn Fn() -> Result<IndexRows> + 'a>;
/// A relation that is worked out once, when first asked.
pub struct Listed<'a> { setting:Option<&'a Setting<'a>>, name: &'static str, columns: &'static [&'static str], make: Make<'a>, rows: SharedRows, open: Option<usize> }
impl<'a> Listed<'a> {
    pub fn new(name: &'static str, columns: &'static [&'static str], make: impl Fn() -> Result<Facts> + 'a) -> Self {
        Self::prepared(name, columns, move || make().map(|rows| Arc::new(Rows::new(rows, columns.len())) as IndexRows))
    }
    fn prepared(name: &'static str, columns: &'static [&'static str], make: impl Fn() -> Result<IndexRows> + 'a) -> Self {
        Listed { setting:None,name, columns, make: Box::new(make), rows: Default::default(), open: None }
    }
    /// Nested definitions have separate databases but use the same identities
    /// and evidence. Reuse intermediate rows within this Setting only.
    fn shared(mut self, s: &'a Setting<'a>) -> Self {
        self.setting=Some(s);
        self.rows=s.projections.lock().unwrap().entry(self.name).or_default().clone();
        self
    }
    /// This column may be unknown.
    pub fn open(self, column: usize) -> Self { Listed { open: Some(column), ..self } }
    fn get(&self) -> Result<&dyn RowIndex> { self.rows.get_or_init(|| (self.make)().map_err(|e| e.to_string())).as_deref().map_err(|e| Error::invalid(e.trim_start_matches("invalid: ").to_string())) }
}
impl Relation for Listed<'_> {
    fn name(&self) -> &str { self.name }
    fn open(&self) -> Option<usize> { self.open }
    fn columns(&self) -> &[&'static str] { self.columns }
    fn cost(&self, known: &[bool]) -> Option<f64> { Some(self.rows.get().and_then(|r| r.as_ref().ok()).map_or_else(|| if known.contains(&true) { 4.0 } else { 10_000.0 }, |r| r.cost(known))) }
    fn rows(&self, known: &[Option<Val>], _: &[bool], take: Take) -> Result<()> { self.get()?.read(self.setting,known,take) }
}
/// A relation whose first column must be given, such as a pattern or a
/// revision; the facts of each are worked out once.
pub struct Asked<'a> { name: &'static str, columns: &'static [&'static str], make: AskedMake<'a>, made: Mutex<FxHashMap<Val, Arc<Rows>>> }
type AskedMake<'a> = Box<dyn Fn(&str) -> Result<Facts> + 'a>;
impl<'a> Asked<'a> { pub fn new(name: &'static str, columns: &'static [&'static str], make: impl Fn(&str) -> Result<Facts> + 'a) -> Self { Asked { name, columns, make: Box::new(make), made: Default::default() } } }
impl Relation for Asked<'_> {
    fn name(&self) -> &str { self.name }
    fn columns(&self) -> &[&'static str] { self.columns }
    fn cost(&self, known: &[bool]) -> Option<f64> { known[0].then(|| if known[1..].contains(&true) { 1.0 } else { 100.0 }) }
    fn rows(&self, known: &[Option<Val>], _: &[bool], take: Take) -> Result<()> {
        let Some(Val::Text(p)) = &known[0] else { return Err(Error::invalid(format!("`{}` needs its {}", self.name, self.columns[0]))) };
        let key = Val::Text(p.clone());
        let old = self.made.lock().unwrap().get(&key).cloned();
        let rows = match old { Some(r) => r, None => {
            let mut all = (self.make)(p)?;
            for r in &mut all { r.0.insert(0, key.clone()); }
            let r = Arc::new(Rows::new(all, self.columns.len()));
            self.made.lock().unwrap().insert(key, r.clone());
            r
        } };
        let mut k = known.to_vec();
        k[0] = None;
        rows.take(&k, take);
        Ok(())
    }
}
/// Facts about one given thing.
pub struct About<'a> { name: &'static str, columns: &'static [&'static str], make: AboutMake<'a>, rank: Option<RankOf<'a>>, search: Option<Rc<dyn Search + 'a>> }
/// What keeps a search of many links within its limit, see
/// [`Relation::begin`] and [`Relation::gave_up`].
pub trait Search { fn begin(&self); fn gave_up(&self) -> bool; }
type RankOf<'a> = Box<dyn Fn(u32) -> u32 + 'a>;
enum AboutMake<'a> { Facts(Box<dyn Fn(u32) -> Result<Facts> + 'a>), Links(Box<dyn Fn(u32) -> Vec<(u32, bool)> + 'a>) }
impl<'a> About<'a> { pub fn new(name: &'static str, columns: &'static [&'static str], make: impl Fn(u32) -> Result<Facts> + 'a) -> Self { About { name, columns, make: AboutMake::Facts(Box::new(make)), rank: None, search: None } }
    /// One that only links a thing to others.
    pub fn links(name: &'static str, columns: &'static [&'static str], make: impl Fn(u32) -> Vec<(u32, bool)> + 'a) -> Self { About { name, columns, make: AboutMake::Links(Box::new(make)), rank: None, search: None } }
    /// See [`Relation::rank`].
    pub fn ranked(self, rank: impl Fn(u32) -> u32 + 'a) -> Self { About { rank: Some(Box::new(rank)), ..self } }
    pub fn limited(self, search: Rc<dyn Search + 'a>) -> Self { About { search: Some(search), ..self } }
}
impl Relation for About<'_> {
    fn name(&self) -> &str { self.name }
    fn columns(&self) -> &[&'static str] { self.columns }
    fn cost(&self, known: &[bool]) -> Option<f64> { known[0].then_some(2.0) }
    fn links(&self, thing: u32, take: &mut dyn FnMut(u32, bool)) -> Result<bool> {
        let AboutMake::Links(f) = &self.make else { return Ok(false) };
        for (i, sure) in f(thing) { take(i, sure); }
        Ok(true)
    }
    fn rank(&self, thing: u32) -> u32 { self.rank.as_ref().map_or(0, |r| r(thing)) }
    fn begin(&self) { if let Some(s) = &self.search { s.begin(); } }
    fn gave_up(&self) -> bool { self.search.as_ref().is_some_and(|s| s.gave_up()) }
    fn rows(&self, known: &[Option<Val>], _: &[bool], take: Take) -> Result<()> {
        let Some(Val::Id(i)) = known[0] else { return Err(Error::invalid(format!("`{}` needs its {}", self.name, self.columns[0]))) };
        let all = match &self.make { AboutMake::Facts(f) => f(i)?, AboutMake::Links(f) => f(i).into_iter().map(|(j, s)| (vec![Val::Id(j)], s)).collect() };
        for (r, sure) in all { if known[1..].iter().zip(&r).all(|(k, v)| k.as_ref().is_none_or(|k| k == v)) { take(&std::iter::once(Val::Id(i)).chain(r).collect::<Vec<_>>(), sure); } }
        Ok(())
    }
}

pub fn id(i: usize) -> Val { Val::Id(i as u32) }
pub fn yes(b: bool) -> Val { Val::Int(b as i64) }
/// Every directory above a path, the nearest first.
pub fn above(path: &str) -> impl Iterator<Item = &str> { path.char_indices().rev().filter(|c| c.1 == '/').map(|(i, _)| &path[..i]).chain((!path.is_empty()).then_some(".")) }


#[cfg(test)]
mod producer_tests {
    use super::*;
    #[test]
    fn costing_does_not_materialize_producers() {
        let list=Listed::new("project", &["from","to"],||panic!("executed table producer"));
        let graph=Linked::new("project",["from","to"],||panic!("executed graph producer"));
        for mask in [[false,false],[true,false],[false,true],[true,true]] {
            assert!(list.cost(&mask).is_some());
            assert!(graph.cost(&mask).is_some());
        }
    }
}
