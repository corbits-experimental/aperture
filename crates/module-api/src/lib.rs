//! Extension ports: languages, index views, analyses and renderers.

use aperture_model::*;
use aperture_store_api::{MetricStore, Vcs};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

pub use tree_sitter;

mod change;
mod compose;
pub mod flow;
mod signal;
pub use change::*;
pub use compose::*;
pub use signal::*;

/// Read access to the project's files while resolving imports.
pub trait ProjectView: Sync {
    fn exists(&self, path: &str) -> bool;
    fn read(&self, path: &str) -> Option<String>;
    /// Every indexed path, sorted.
    fn paths(&self) -> &[String];
    /// The imports already extracted from a file.
    fn imports(&self, _path: &str) -> Vec<ImportFact> { vec![] }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ImportTarget {
    File(String),
    /// Something inside a file that only name resolution can find, such as an
    /// inline module, an enum, or a module exported under another name.
    Within { file: String, path: Vec<String> },
    /// A dependency outside the project.
    Package { manager: String, name: String },
}

/// Resolves specifiers for one project state. Built once per resolve so that
/// configuration (tsconfig, Cargo.toml, go.mod) is read once.
pub trait ImportResolver: Send + Sync {
    fn resolve(&self, from: &str, import: &ImportFact, project: &dyn ProjectView) -> Vec<ImportTarget>;
    /// Rewrite a specifier written inside `depth` nested inline modules as if
    /// it stood at the top of its file.
    fn from_top(&self, specifier: &str, _depth: u32) -> String { specifier.into() }
    /// Whether an import depends on where a name is defined rather than on the
    /// module that passes it on. True where that module is not run for it.
    fn sees_through(&self) -> bool { false }
    /// Files that share a namespace with `path` without importing each other.
    fn same_scope(&self, _path: &str, _project: &dyn ProjectView) -> Vec<String> {
        vec![]
    }
}

/// Shared by whatever walks syntax trees while the index is made.
pub const NESTING: Limit = Limit::new("nesting", 500, "Levels of a syntax tree that the index and patterns look at. Code nested deeper counts as a parse error.").within(20, 20_000).indexed();
pub const LIMITS: &[&Limit] = &[&NESTING];

pub trait LanguageModule: Send + Sync {
    fn id(&self) -> &'static str;
    fn version(&self) -> u32;
    fn matches(&self, path: &str) -> bool;
    /// Files whose change invalidates import resolution, by file name.
    fn config_files(&self) -> &[&'static str] {
        &[]
    }
    /// Is this symbol a test, or part of one, although its file is not?
    fn is_test(&self, _n: &Node<'_>) -> bool { false }
    /// The file extension that selects the grammar for a language of this
    /// name; one module may know several, such as `typescript` and `tsx`.
    fn extension(&self, name: &str) -> Option<&'static str>;
    fn parse(&self, path: &str, src: &str) -> Option<tree_sitter::Tree>;
    /// Text before and after a fragment that makes it a valid file, by the
    /// kind of place it could come from; likelier ones first.
    fn frames(&self) -> &'static [(&'static str, &'static str)] { &[("", "")] }
    /// Nodes whose bracketed content the grammar leaves as bare tokens, such
    /// as macro arguments, with the frames that let it be parsed as code.
    fn opaque(&self) -> Option<(&'static str, &'static [(&'static str, &'static str)])> { None }
    fn extract(&self, path: &str, src: &str, tree: &tree_sitter::Tree, limits: &Limits) -> FileFacts;
    /// Leaf tokens with identifiers and literals normalized, for structural
    /// search. Works on fragments that do not parse cleanly.
    fn tokens(&self, path: &str, src: &str) -> Vec<(Span, u64)>;
    /// Kept for as long as no file comes or goes and no configuration changes.
    fn resolver(&self, project: &dyn ProjectView) -> std::sync::Arc<dyn ImportResolver>;
    /// What the parts of the standard library hold and give back, as far as
    /// it leads from one type of a project to another. One rule a line:
    ///
    /// ```text
    /// Vec,List .iter .rev = Self          # what these methods give back
    /// Vec,List .map .find (fn(0)) = List<$>   # what they take, `0` being the
    ///                                     # first thing a list is made for and
    ///                                     # `$` what the function gives back
    /// Vec,List .[] = 0                    # an element; `.[*]` at an index,
    ///                                     # `.?` once it is waited for
    /// Arc,Box = 0                         # these stand for what is in them
    /// useRef() = Ref<0>                   # a function
    /// * .clone = Self                     # any type
    /// Lists : Vec,List                    # a name for several
    /// - .get .push                        # names that say nothing of a type
    /// ```
    fn library(&self) -> &'static str { "" }
    /// Grammar-specific vocabulary for syntax analyses.
    fn vocabulary(&self) -> &'static Vocabulary;
}

/// How generic analyses read a grammar without knowing the language.
pub struct Vocabulary {
    pub functions: &'static [&'static str],
    /// Nodes that add a decision point.
    pub branches: &'static [&'static str],
    /// Nodes that also deepen nesting.
    pub nesting: &'static [&'static str],
    pub loops: &'static [&'static str],
    pub binary: &'static [&'static str],
    pub short_circuit: &'static [&'static str],
    pub calls: &'static [&'static str],
    /// `(node kind, substring of its callee or text)` that allocate.
    pub allocations: &'static [(&'static str, &'static str)],
    pub parameters: &'static [&'static str],
    /// In which order the parts of a node run and where their values go.
    pub flow: &'static flow::Flow,
    /// What well-known calls do with what they are given, one a line, as in
    /// `$S.trim(): $S -> result`.
    pub models: &'static str,
    /// Methods that the language or its standard library calls by name, such
    /// as `toString`.
    pub implicit: &'static [&'static str],
    /// Supertypes that call nothing of what extends them.
    pub inert: &'static [&'static str],
}

/// An analysis that needs the syntax tree. Runs during indexing and is cached
/// with the file's facts.
pub trait SyntaxAnalysis: Send + Sync {
    fn id(&self) -> &'static str;
    fn version(&self) -> u32;
    /// Add metrics to `facts.defs[_].metrics` or push to `facts.findings`.
    fn visit(&self, src: &str, tree: &tree_sitter::Tree, vocab: &Vocabulary, limits: &Limits, facts: &mut FileFacts);
}

/// Tells which files were touched, so that a project need not be walked.
pub trait Watcher: Send + Sync {
    /// Paths created, changed or removed since the last call, relative to the
    /// root; a directory stands for all it contains. `None` if some may be
    /// missing: then walk.
    fn changes(&self) -> Option<Vec<String>>;
    /// Is asking quicker than a walk that takes this long?
    fn beats(&self, walk: std::time::Duration) -> bool;
}

/// A program that writes an index for a [`ViewProvider`] to import.
pub trait Indexer: Send + Sync {
    fn id(&self) -> &str;
    /// Does it describe this file?
    fn covers(&self, path: &str) -> bool;
    fn applies(&self, root: &std::path::Path) -> bool;
    /// Seconds.
    fn timeout(&self) -> u64 { 1800 }
    /// What to run in `root` so that a SCIP index ends up in `output`; `None`
    /// if the program is not installed. `work` is kept between runs.
    fn command(&self, root: &std::path::Path, work: &std::path::Path, output: &std::path::Path) -> Result<Option<Vec<String>>>;
}
/// Imports facts from an external index.
pub trait ViewProvider: Send + Sync {
    fn view(&self) -> ViewId;
    /// Parse an index file. `source` returns current text and blob id by path.
    fn import(&self, bytes: &[u8], source: &dyn Fn(&str) -> Option<(Arc<str>, BlobId)>) -> Result<ViewImport>;
}
#[derive(Default)]
pub struct ViewImport {
    pub documents: Vec<IndexedDocument>,
    /// `(path, reason)` for documents that do not match the source.
    pub rejected: Vec<(String, String)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Param {
    pub name: String,
    pub help: String,
    #[serde(default)]
    pub default: Value,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub id: String,
    #[serde(default)]
    pub version: u32,
    /// The question it answers.
    pub question: String,
    #[serde(default)]
    pub params: Vec<Param>,
    #[serde(default)]
    pub needs_history: bool,
    /// Which of `lines`, `facts`-derived data the analysis reads, for the docs.
    #[serde(default)]
    pub reads: Vec<String>,
    /// Reports that include this one unless the project says otherwise, such
    /// as `review`, `problems` or `smells`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub part_of: Vec<String>,
}
impl Manifest {
    pub fn new(id: &str, question: &str) -> Self {
        Manifest { id: id.into(), version: 1, question: question.into(), params: vec![], needs_history: false, reads: vec![], part_of: vec![] }
    }
    pub fn param(mut self, name: &str, help: &str, default: impl Into<Value>) -> Self {
        self.params.push(Param { name: name.into(), help: help.into(), default: default.into() });
        self
    }
    pub fn part_of(mut self, report: &str) -> Self {
        self.part_of.push(report.into());
        self
    }
    pub fn history(mut self) -> Self {
        self.needs_history = true;
        self
    }
}

/// Everything an analysis may read. It cannot write to any store.
pub struct AnalysisContext<'a> {
    /// The analysis that runs.
    pub id: &'a str,
    /// It runs for another one.
    pub nested: bool,
    /// Everything registered, for reports made of parts.
    pub analyses: &'a [Arc<dyn Analysis>],
    pub file_signals: &'a [Arc<dyn FileSignal>],
    pub change_signals: &'a [Arc<dyn ChangeSignal>],
    pub tests: &'a Tests,
    /// See [`AnalysisContext::shared`].
    pub memo: &'a Memo,
    /// Use [`AnalysisContext::kept`].
    pub load_kept: &'a (dyn Fn() -> Result<Kept> + Sync),
    /// Use [`AnalysisContext::graph`].
    pub load_graph: &'a (dyn Fn() -> Result<Arc<CodeGraph>> + Sync),
    pub files: &'a dyn FactsView,
    pub config: &'a toml_value::Config,
    pub vcs: Option<&'a dyn Vcs>,
    pub metrics: Option<&'a dyn MetricStore>,
    pub params: Params,
    /// Runs another analysis, for reports made of several.
    pub run: &'a (dyn Fn(&str, Value) -> Result<Report> + Sync),
    /// Symbols and files changed since a revision, up to another or to the
    /// working tree.
    pub changes: &'a (dyn Fn(&str, Option<&str>) -> Result<Changes> + Sync),
}
#[derive(Clone, Debug, Default)]
pub struct Changes { pub files: Vec<aperture_store_api::FileChange>, pub symbols: Vec<SymbolChange> }
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct SymbolChange {
    /// added, removed, moved, renamed, signature or modified
    pub change: String,
    pub kind: String,
    pub name: String,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_name: Option<String>,
    /// Signatures.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub before: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub after: String,
    pub exported: bool,
    /// Uses in the current index.
    pub references: usize,
    /// The symbol now, if the index has it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<NodeId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    pub was_exported: bool,
    /// Cyclomatic complexity before and after; zero where it does not exist.
    pub complexity: (u32, u32),
    /// What was measured of it before, such as `cognitive`.
    #[serde(skip)]
    pub measured: Vec<(String, f64)>,
}
/// `trust` in tenths: whole numbers add up the same in any order.
pub fn tenths(c: Confidence) -> u64 { match c { Confidence::Exact => 10, Confidence::Scoped => 9, Confidence::Heuristic => 3 } }
/// How much a reference counts, by how sure it is.
pub fn trust(c: Confidence) -> f64 { tenths(c) as f64 / 10.0 }
/// Uses as they run, not only as they are written: a call of an interface
/// method reaches its implementations, and a function in a table goes where
/// the table goes. Imports are left out.
pub struct Uses { pub graph: Arc<CodeGraph>, pub dispatch: Arc<Dispatch> }
impl Uses {
    /// How much a call counts for one of the `n` methods that it may run.
    fn share(c: Confidence, n: usize) -> f64 { trust(c) * (1.0 / n.max(1) as f64).max(trust(Confidence::Heuristic)) }
    fn written<'a>(it: impl Iterator<Item = (Edge<'a>, usize)>) -> impl Iterator<Item = (Edge<'a>, usize)> { it.filter(|(e, _)| e.kind.is_use() && e.detail() != "import") }
    /// Users of a symbol, and how likely each one is.
    pub fn of(&self, i: usize) -> impl Iterator<Item = (usize, f64)> + '_ {
        Self::written(self.graph.inc(i)).map(|(e, j)| (j, trust(e.confidence())))
            .chain(self.dispatch.above(i).flat_map(move |m| { let n = self.dispatch.below(m).len(); self.graph.inc(m).filter(|(e, _)| e.kind == EdgeKind::Calls).map(move |(e, j)| (j, Self::share(e.confidence(), n))) }))
            .chain(self.dispatch.holder(i).map(|h| (h, trust(Confidence::Scoped))))
    }
    /// What a symbol uses, likewise.
    pub fn by(&self, i: usize) -> impl Iterator<Item = (usize, f64)> + '_ {
        Self::written(self.graph.out(i)).flat_map(move |(e, j)| {
            let n = if e.kind == EdgeKind::Calls { self.dispatch.below(j).len() } else { 0 };
            std::iter::once((j, trust(e.confidence()))).chain(self.dispatch.below(j).take(n).map(move |o| (o, Self::share(e.confidence(), n))))
        }).chain(self.dispatch.holds(i).map(|h| (h, trust(Confidence::Scoped))))
    }
    /// Places that may call it only by way of a supertype.
    pub fn dispatched(&self, i: usize) -> impl Iterator<Item = (Edge<'_>, usize)> + '_ { self.dispatch.above(i).flat_map(|m| self.graph.inc(m).filter(|(e, _)| e.kind == EdgeKind::Calls)) }
}
/// Which files depend on which, as node positions, with a weight that grows
/// slowly: repeated use matters less than use from many places. Two files are
/// tied by an import or by a name that one uses of the other; a call of a
/// method whose type came from elsewhere adds weight to a tie but makes none.
/// Guesses are left out, because among many files they add up to ties that do
/// not exist; so are a parent naming its child modules, which is not a
/// dependency, and what tests inside a file use.
fn file_links(g: &CodeGraph, tests: &Tests) -> Vec<(usize, usize, f64)> {
    let by_path: std::collections::HashMap<&str, usize> = g.files().map(|(i, n)| (n.path(), i)).collect();
    let mut inner: std::collections::HashMap<&str, Vec<Span>> = Default::default();
    for (_, n) in g.symbols().filter(|(_, n)| n.sub() == "module" && !tests.file(n.path()) && tests.symbol(n)) { inner.entry(n.path()).or_default().push(Span { start: n.start, end: n.end }); }
    let mut w: std::collections::BTreeMap<(usize, usize), (u64, bool)> = Default::default();
    for (i, n) in g.nodes() {
        let Some(a) = by_path.get(n.path()) else { continue };
        for (e, j) in g.out(i).filter(|(e, _)| e.kind.is_use() && e.confidence() > Confidence::Heuristic || e.kind == EdgeKind::Imports && e.detail().split(':').next() != Some("mod")) {
            if inner.get(e.path()).is_some_and(|v| v.iter().any(|s| s.start <= e.start && e.end <= s.end)) { continue; }
            let to = g.at(j);
            let Some(b) = by_path.get(to.path()).filter(|b| *b != a) else { continue };
            let t = w.entry((*a, *b)).or_default();
            t.0 += tenths(e.confidence());
            t.1 |= e.kind == EdgeKind::Imports || !SymbolKind::parse(to.sub()).is_some_and(|k| k.is_member());
        }
    }
    w.into_iter().filter(|x| x.1.1).map(|((a, b), (w, _))| (a, b, (w as f64 / 10.0).ln_1p())).collect()
}
pub trait FactsView: Sync {
    fn paths(&self) -> Vec<String>;
    fn facts(&self, path: &str) -> Option<Arc<FileFacts>>;
    /// Extract facts for a historical blob, using the cache.
    fn historical(&self, path: &str, blobs: &[BlobId]) -> Result<Vec<Option<Arc<FileFacts>>>>;
    fn source(&self, path: &str) -> Option<String>;
    /// The same, and whether the index is about this very text.
    fn source_now(&self, path: &str) -> Option<(String, bool)>;
    /// Normalized tokens of any text; `path` selects the grammar.
    fn tokens(&self, path: &str, src: &str) -> Vec<(Span, u64)>;
    fn parse(&self, path: &str, src: &str) -> Option<tree_sitter::Tree>;
    /// See [`LanguageModule::frames`].
    fn frames(&self, path: &str) -> &'static [(&'static str, &'static str)];
    /// See [`LanguageModule::opaque`].
    fn opaque(&self, path: &str) -> Option<(&'static str, &'static [(&'static str, &'static str)])>;
    /// See [`LanguageModule::extension`].
    fn extension(&self, language: &str) -> Result<&'static str>;
    /// See [`LanguageModule::vocabulary`].
    fn vocabulary(&self, _path: &str) -> Option<&'static Vocabulary> { None }
    fn limits(&self) -> &Limits;
    /// The language of a file, or `None` if it is not code.
    fn language(&self, path: &str) -> Option<&'static str>;
}
impl AnalysisContext<'_> {
    /// What `[limits]` says of this one.
    pub fn limit(&self, l: &Limit) -> usize { self.config.limits.size(l) }
    /// The whole graph. Loading it takes seconds for millions of lines, so
    /// ask only when it is needed.
    pub fn graph(&self) -> Result<Arc<CodeGraph>> { (self.load_graph)() }
    /// Like `shared`, but later requests find it too, until the index changes.
    /// It may depend on the graph and the configuration, not on parameters
    /// that `key` does not name.
    pub fn kept<T: std::any::Any + Send + Sync>(&self, key: &str, make: impl FnOnce() -> Result<T>) -> Result<Arc<T>> { (self.load_kept)()?.index.get(key, make) }
    /// A place that stays through changes, for what follows from the text of a
    /// file alone. Whoever uses it must check that the text is the same.
    pub fn kept_by_content<T: std::any::Any + Send + Sync + Default>(&self, key: &str) -> Result<Arc<T>> { (self.load_kept)()?.content.get(key, || Ok(T::default())) }
    /// See [`Dispatch`].
    pub fn dispatch(&self) -> Result<Arc<Dispatch>> { self.kept("dispatch", || Ok(Dispatch::new(&*self.graph()?))) }
    /// Who depends on whom, through dynamic dispatch too.
    pub fn uses(&self) -> Result<Uses> { Ok(Uses { graph: self.graph()?, dispatch: self.dispatch()? }) }
    /// See `file_links`.
    pub fn file_links(&self) -> Result<Arc<Vec<(usize, usize, f64)>>> { self.shared("file links", || Ok(file_links(&*self.graph()?, self.tests))) }
    /// Tests paths against a glob or a directory; empty means everywhere.
    pub fn within(&self, p: &str) -> Result<impl Fn(&str) -> bool + use<>> {
        let p = p.trim_end_matches('/').trim_start_matches("./").to_string();
        let g = globset::Glob::new(&p).map_err(|e| Error::invalid(format!("path: {e}")))?.compile_matcher();
        Ok(move |x: &str| p.is_empty() || p == "." || x == p || x.strip_prefix(&p).is_some_and(|r| r.starts_with('/')) || g.is_match(x))
    }
    /// Matches the shared `path` parameter: a glob or a directory. Generated
    /// code is excluded unless a file is named exactly.
    pub fn scope(&self) -> Result<impl Fn(&Node<'_>) -> bool + use<>> { self.scope_of(self.params.str("path")) }
    /// The same for another path; an empty one means the whole project.
    pub fn scope_of(&self, p: &str) -> Result<impl Fn(&Node<'_>) -> bool + use<>> {
        let (ok, p) = (self.within(p)?, p.trim_start_matches("./").to_string());
        Ok(move |n: &Node<'_>| ok(n.path()) && (n.path() == p || !n.attrs().contains("\"generated\":true")))
    }
}
/// A numeric attribute of a node, such as `complexity`.
pub fn metric(n: &Node<'_>, name: &str) -> Option<f64> {
    serde_json::from_str::<Value>(n.attrs()).ok()?.get(name)?.as_f64()
}
pub fn location(n: &Node<'_>) -> Location { Location { id: Some(n.id), path: n.path().to_string(), line: n.line } }
/// Enough digits to tell scores apart, and few enough to read.
pub fn thousandths(x: f64) -> f64 { (x * 1000.0).round() / 1000.0 }
pub fn rank(n: &Node<'_>, value: f64, extra: impl IntoIterator<Item = (&'static str, Value)>) -> RankItem {
    RankItem { label: if n.qname().is_empty() { n.name().to_string() } else { n.qname().to_string() }, value, at: location(n), extra: extra.into_iter().map(|(k, v)| (k.to_string(), v)).collect() }
}
/// Nest path-keyed leaves `(path, label, size, color, at)` into directories.
pub fn path_tree(leaves: Vec<(String, String, f64, f64, Location)>) -> TreeNode {
    let mut root = TreeNode { label: ".".into(), size: 0.0, color: 0.0, at: None, children: vec![] };
    for (path, label, size, color, at) in leaves {
        let mut t = &mut root;
        for part in path.split('/').chain((!label.is_empty()).then_some(label.as_str())) {
            let i = match t.children.iter().position(|c| c.label == part) { Some(i) => i, None => { t.children.push(TreeNode { label: part.into(), size: 0.0, color: 0.0, at: None, children: vec![] }); t.children.len() - 1 } };
            t = &mut t.children[i];
        }
        (t.size, t.color, t.at) = (size, color, Some(at));
    }
    fn roll(t: &mut TreeNode) {
        for c in &mut t.children { roll(c); }
        if !t.children.is_empty() && t.at.is_none() {
            t.size = t.children.iter().map(|c| c.size).sum();
            t.color = t.children.iter().map(|c| c.color).fold(0.0, f64::max);
        }
        while t.children.len() == 1 && t.children[0].at.is_none() && !t.children[0].children.is_empty() {
            let c = t.children.remove(0);
            t.label = if t.label == "." { c.label } else { format!("{}/{}", t.label, c.label) };
            t.children = c.children;
        }
    }
    roll(&mut root);
    root
}

/// Validated parameters: unknown names are rejected before `run`.
#[derive(Clone, Debug, Default)]
pub struct Params(pub serde_json::Map<String, Value>);
impl Params {
    pub fn build(manifest: &Manifest, given: &serde_json::Map<String, Value>) -> Result<Self> {
        let mut out = serde_json::Map::new();
        for p in &manifest.params {
            out.insert(p.name.clone(), p.default.clone());
        }
        for (k, v) in given {
            let Some(p) = manifest.params.iter().find(|p| p.name == *k) else {
                let known: Vec<_> = manifest.params.iter().map(|p| p.name.as_str()).collect();
                return Err(Error::invalid(format!("{} has no parameter `{k}`; it accepts: {}", manifest.id, known.join(", "))));
            };
            out.insert(k.clone(), coerce(p, v)?);
        }
        Ok(Params(out))
    }
    pub fn str(&self, k: &str) -> &str {
        self.0.get(k).and_then(Value::as_str).unwrap_or("")
    }
    pub fn usize(&self, k: &str) -> usize {
        self.0.get(k).and_then(Value::as_u64).unwrap_or(0) as usize
    }
    pub fn f64(&self, k: &str) -> f64 {
        self.0.get(k).and_then(Value::as_f64).unwrap_or(0.0)
    }
    pub fn bool(&self, k: &str) -> bool {
        self.0.get(k).and_then(Value::as_bool).unwrap_or(false)
    }
}
/// The CLI passes strings; accept them for typed parameters.
fn coerce(p: &Param, v: &Value) -> Result<Value> {
    let bad = || Error::invalid(format!("parameter `{}` expects a {}", p.name, match p.default {
        Value::Bool(_) => "boolean", Value::Number(_) => "non-negative number", _ => "string" }));
    match (&p.default, v) {
        (Value::Bool(_), Value::Bool(_)) | (Value::String(_), Value::String(_)) => Ok(v.clone()),
        (Value::Bool(_), Value::String(s)) => s.parse::<bool>().map(Value::from).map_err(|_| bad()),
        (Value::Number(d), _) => {
            let n = match v { Value::Number(n) => n.as_f64(), Value::String(s) => s.parse().ok(), _ => None };
            let n = n.filter(|n| *n >= 0.0 && n.is_finite()).ok_or_else(bad)?;
            if d.is_u64() { if n.fract() == 0.0 { Ok(Value::from(n as u64)) } else { Err(bad()) } } else { Ok(Value::from(n)) }
        }
        (Value::Null, _) => Ok(v.clone()),
        _ => Err(bad()),
    }
}

pub trait Analysis: Send + Sync {
    fn manifest(&self) -> Manifest;
    fn run(&self, cx: &AnalysisContext) -> Result<Report>;
    /// Has the project configured what this needs? If not, reports leave it
    /// out.
    fn applies(&self, _config: &toml_value::Config) -> bool { true }
}

pub trait Renderer: Send + Sync {
    fn id(&self) -> &'static str;
    /// Whether this format suits the shape.
    fn supports(&self, shape: &Shape) -> bool;
    fn render(&self, report: &Report) -> Result<String>;
}

/// Extra commands only one language can offer.
pub trait LanguageExtension: Send + Sync {
    fn language(&self) -> &'static str;
    fn commands(&self) -> Vec<Manifest>;
    fn run(&self, root: &std::path::Path, command: &str, params: &Params, limits: &Limits) -> Result<Value>;
}

pub mod toml_value {
    //! Project configuration (`aperture.toml`).
    use serde::{Deserialize, Serialize};
    use std::collections::BTreeMap;
    #[derive(Clone, Debug, Default, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct Config {
        pub ignore: Vec<String>,
        pub store: Store,
        #[serde(rename = "layer")]
        pub layers: Vec<Layer>,
        pub layering: Layering,
        #[serde(rename = "plugin")]
        pub plugins: Vec<Plugin>,
        #[serde(rename = "rule")]
        pub rules: Vec<Rule>,
        #[serde(rename = "indexer")]
        pub indexers: Vec<IndexerConfig>,
        pub precise: Precise,
        /// What reports are made of, by report. A new name makes a new report.
        pub compose: BTreeMap<String, Compose>,
        /// Parameters that analyses take here unless told otherwise.
        pub defaults: BTreeMap<String, serde_json::Map<String, serde_json::Value>>,
        #[serde(rename = "signal")]
        pub signals: Vec<Signal>,
        /// SARIF files that other tools write, relative to the project.
        pub reports: Vec<String>,
        pub history: History,
        pub tests: TestFiles,
        /// See [`aperture_model::limits`].
        pub limits: aperture_model::Limits,
        /// More models of calls, by language.
        pub models: BTreeMap<String, String>,
    }
    #[derive(Clone, Debug, Default, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct Compose {
        /// For a report that this file defines: the question it answers.
        pub question: String,
        /// Exactly these, in this order.
        pub parts: Option<Vec<String>>,
        /// These too.
        pub add: Vec<String>,
        pub off: Vec<String>,
        /// How much each signal counts, for `risk` and `change-risk`.
        pub weights: BTreeMap<String, f64>,
    }
    /// Makes a signal of what an analysis ranks.
    #[derive(Clone, Debug, Default, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Signal {
        pub id: String,
        /// file or change
        pub of: String,
        pub analysis: String,
        #[serde(default)]
        pub params: serde_json::Map<String, serde_json::Value>,
        /// How several values for one file, or a change's files, become one:
        /// max or sum.
        #[serde(default)]
        pub combine: String,
        #[serde(default)]
        pub weight: f64,
        #[serde(default)]
        pub about: String,
    }
    /// How commit messages tell a fix, if not in the usual English words.
    #[derive(Clone, Debug, Default, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct History { pub fix_words: Option<Vec<String>>, pub not_fix_words: Option<Vec<String>> }
    /// Globs for test files beyond the usual names, and for files that only
    /// look like tests.
    #[derive(Clone, Debug, Default, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct TestFiles { pub paths: Vec<String>, pub except: Vec<String> }
    /// Code that should not appear, or should be looked at.
    #[derive(Clone, Debug, Default, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Rule {
        pub id: String,
        #[serde(default)]
        pub language: String,
        /// Code with holes, in `language`.
        #[serde(default)]
        pub pattern: String,
        /// Or a question in the query language; what it finds is wrong.
        #[serde(default)]
        pub query: String,
        /// May mention the pattern's holes, as in "use expect() on $X", or the
        /// names that the query gives.
        pub message: String,
        /// note, warning or error
        #[serde(default)]
        pub severity: String,
        /// Globs or directories; everywhere if empty.
        #[serde(default)]
        pub paths: Vec<String>,
        #[serde(default)]
        pub except: Vec<String>,
        #[serde(default)]
        pub inside: String,
        #[serde(default)]
        pub not_inside: String,
        #[serde(default)]
        pub has: String,
        #[serde(default)]
        pub not_has: String,
    }
    impl Rule {
        /// How bad it is, if the rule is written as it should be.
        pub fn check(&self) -> aperture_model::Result<aperture_model::Severity> {
            use aperture_model::{Error, Severity};
            let bad = |t: &str| Err(Error::invalid(format!("rule {}: {t}", self.id)));
            let narrowed = [&self.language, &self.inside, &self.not_inside, &self.has, &self.not_has].iter().any(|s| !s.is_empty());
            match (self.pattern.is_empty(), self.query.is_empty()) {
                (true, true) => return bad("give a `pattern` with its `language`, or a `query`"),
                (false, false) => return bad("give a `pattern` or a `query`, not both"),
                (true, false) if narrowed => return bad("`language`, `inside`, `not_inside`, `has` and `not_has` belong to a `pattern`; say it in the `query` instead"),
                (false, true) if self.language.is_empty() => return bad("say which `language` the pattern is in"),
                _ => {}
            }
            match self.severity.as_str() { "" | "warning" => Ok(Severity::Warning), "note" => Ok(Severity::Note), "error" => Ok(Severity::Error), s => bad(&format!("severity `{s}`; use note, warning or error")) }
        }
    }
    /// A program that writes a SCIP index to the file `{output}`.
    #[derive(Clone, Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct IndexerConfig {
        pub name: String,
        pub command: Vec<String>,
        /// File extensions it describes.
        pub extensions: Vec<String>,
        #[serde(default = "half_an_hour")]
        pub timeout_seconds: u64,
    }
    fn half_an_hour() -> u64 { 1800 }
    /// When indexers run by themselves in a trusted project.
    #[derive(Clone, Debug, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct Precise {
        pub auto: bool,
        /// Wait until nothing has changed for this long.
        pub quiet_seconds: u64,
    }
    impl Default for Precise { fn default() -> Self { Precise { auto: true, quiet_seconds: 20 } } }
    /// Backend names; empty means the default.
    #[derive(Clone, Debug, Default, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct Store {
        pub graph: String,
        pub text: String,
        pub metrics: String,
    }
    #[derive(Clone, Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Layer {
        pub name: String,
        pub paths: Vec<String>,
        #[serde(default)]
        pub may_use: Vec<String>,
    }
    #[derive(Clone, Debug, Default, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct Layering {
        pub ignore_type_only: bool,
        pub ignore_tests: bool,
        pub baseline: Option<String>,
    }
    #[derive(Clone, Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Plugin {
        pub name: String,
        pub command: Vec<String>,
        #[serde(default = "default_timeout")]
        pub timeout_seconds: u64,
        /// The longest answer that is read.
        #[serde(default = "default_output")]
        pub output_mb: u64,
    }
    fn default_output() -> u64 {
        64
    }
    fn default_timeout() -> u64 {
        30
    }
}
