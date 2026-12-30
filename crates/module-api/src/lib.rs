//! Extension ports: languages, index views, analyses and renderers.

use aperture_model::*;
use aperture_store_api::{MetricStore, Vcs};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

pub use tree_sitter;

/// Parts of a text that its tree leaves out, since the rest is only understood
/// without them: `LanguageModule::parse` may do so where code is broken.
pub fn left_out(tree: &tree_sitter::Tree) -> Vec<std::ops::Range<usize>> {
    let mut from = 0;
    tree.included_ranges().iter().filter_map(|r| { let gap = from..r.start_byte; from = r.end_byte; (!gap.is_empty()).then_some(gap) }).collect()
}
/// Whether a tree tells all of its text, without an error.
pub fn is_whole(tree: &tree_sitter::Tree) -> bool { !tree.root_node().has_error() && left_out(tree).is_empty() }

mod change;
pub mod catalogue;
mod batch;
mod compose;
pub mod flow;
mod measure;
mod signal;
pub use change::*;
pub use compose::*;
pub use measure::*;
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
    /// Rewrite a specifier written `inside` modules that are written in place,
    /// outermost first, as if it stood at the top of its file.
    fn from_top(&self, specifier: &str, _inside: &[&str]) -> String { specifier.into() }
    /// Is what an import calls `name` the file at `path` itself, and not
    /// something of that name in it? `from package import module`.
    fn names_file(&self, _from: &str, _specifier: &str, _name: &str, _path: &str) -> bool { false }
    /// Does code in `inner` see what `outer` keeps to itself, when it takes
    /// all that `outer` has?
    fn within(&self, _outer: &str, _inner: &str) -> bool { true }
    /// Whether all other files see what this one defines without importing it.
    /// Asked only of files that import and export nothing.
    fn for_all(&self, _path: &str) -> bool { false }
    /// Files, nearest first, that define what a test runner passes to the tests
    /// of `path`, besides that file itself: `conftest.py`.
    fn fixtures(&self, _path: &str) -> Vec<String> { vec![] }
    /// Files that share a namespace with `path` without importing each other.
    fn same_scope(&self, _path: &str, _project: &dyn ProjectView) -> Vec<String> {
        vec![]
    }
}

/// Shared by whatever walks syntax trees while the index is made.
pub const NESTING: Limit = Limit::new("nesting", 500, "Levels of a syntax tree that the index and patterns look at. Code nested deeper counts as a parse error.").within(20, 20_000).indexed();
pub const LIMITS: &[&Limit] = &[&NESTING];

/// Snapshot-local language evidence, independent of report formatting.
pub type ImportFilter = fn(&CodeGraph,&Edge<'_>)->Option<bool>;
pub struct GraphPredicate {
    /// Membership depends only on the file endpoints and their import edges.
    pub import_local: Option<ImportFilter>,
    pub schema: PredicateSchema,
    pub compute: fn(&CodeGraph, &Progress) -> Result<PredicateBatch>,
}
pub trait LanguageModule: Send + Sync {
    fn predicates(&self) -> Vec<GraphPredicate> { vec![] }
    fn id(&self) -> &'static str;
    fn version(&self) -> u32;
    /// Of the files that it reads, without the dot.
    fn extensions(&self) -> &'static [&'static str];
    fn matches(&self, path: &str) -> bool { path.rsplit_once('.').is_some_and(|(_, e)| self.extensions().contains(&e)) }
    /// Files whose change invalidates import resolution, by file name.
    fn config_files(&self) -> &[&'static str] {
        &[]
    }
    /// Is this symbol a test, or part of one, although its file is not?
    fn is_test(&self, _n: &Node<'_>) -> bool { false }
    /// By the name of a file of this language, without its directories: does
    /// it have tests? Whoever does not define it follows what is usual.
    fn is_test_file(&self, name: &str) -> bool { signal::usual_test_file(name) }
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
    /// Record .[*] .* = 1                  # `.*` is any part that has no rule
    /// FC .() (0)                          # it can be called, and takes that
    /// [*] -> __getitem__                  # the method that `x[i]` runs
    /// global window = Window              # a variable that is always there
    /// Lists : Vec,List                    # a name for several
    /// - .get .push                        # names that say nothing of a type
    /// ```
    fn library(&self) -> &'static str { "" }
    /// The packages written here and where others enter them. `project` knows
    /// its files, not what is imported in them.
    fn packages(&self, _project: &dyn ProjectView) -> Vec<Package> { vec![] }
    /// The rules of the language, as far as they matter beyond its files.
    fn semantics(&self) -> &'static Semantics;
    /// Grammar-specific vocabulary for syntax analyses.
    fn vocabulary(&self) -> &'static Vocabulary;
}

/// A package that this project makes, for itself or for others.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Package {
    /// Its directory; what is in a package further in belongs to that one.
    pub dir: String,
    pub name: String,
    pub language: &'static str,
    /// Where others enter it. `None` if that cannot be told; a program has
    /// none, and that is known.
    pub entries: Option<Vec<Entry>>,
    /// It says that it is never published: whoever uses it is in this project.
    pub private: bool,
}
/// A file whose names others can use.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    /// How others ask for it, after the name of the package; often empty.
    pub name: String,
    pub file: String,
    /// All that it imports is offered on, not only what it says so of.
    pub all_imports: bool,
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
    /// Those of them, or what stands in them, that a caller may leave out.
    pub optional: &'static [&'static str],
    /// After these, and in the second ones, arguments are given by name, so
    /// that their order means nothing.
    pub by_name: (&'static [&'static str], &'static [&'static str]),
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
    /// What a value of it stands for. A project's symbols, paths and revisions
    /// are looked up before the analysis runs, whoever wrote it.
    #[serde(default, skip_serializing_if = "Takes::is_text")]
    pub takes: Takes,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Takes {
    #[default]
    Text,
    /// A file, directory or glob of the project.
    Path,
    /// A symbol by any of its names, or a file. The analysis gets the id of
    /// the symbol, or the path.
    Symbol,
    /// Something that Git can resolve.
    Revision,
}
impl Takes {
    fn is_text(&self) -> bool { *self == Takes::Text }
    pub fn word(self) -> &'static str { match self { Takes::Text => "text", Takes::Path => "a path", Takes::Symbol => "a symbol or file", Takes::Revision => "a revision" } }
}
impl Param {
    /// As it says itself, or by what everybody calls it.
    pub fn takes(&self) -> Takes { match (self.takes, self.name.as_str()) { (Takes::Text, "path") => Takes::Path, (Takes::Text, "from" | "to") => Takes::Revision, (t, _) => t } }
}
/// Another analysis, and what to ask it. A text `$word` stands for the
/// parameter `word` of the one that needs it, as `${word}` does within a text.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Need {
    pub analysis: String,
    #[serde(default)]
    pub params: serde_json::Map<String, Value>,
}
impl Need {
    /// The parameters to run it with, given those of the one that needs it.
    pub fn filled(&self, own: &Params) -> Value {
        let fill = |v: &Value| {
            let Some(s) = v.as_str() else { return v.clone() };
            if let Some(p) = s.strip_prefix('$').and_then(|k| own.0.get(k)) { return p.clone(); }
            Value::from(own.0.iter().fold(s.to_string(), |t, (k, p)| t.replace(&format!("${{{k}}}"), &p.as_str().map_or(p.to_string(), String::from))))
        };
        Value::Object(self.params.iter().map(|(k, v)| (k.clone(), fill(v))).collect())
    }
}
/// The producer promises that its predicate results are pure functions of
/// the request and this version. The host includes declared UTF-8 files in
/// the request. A missing file is represented by null.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PredicateCache {
    /// Probe external state before lookup; responses must confirm the revision.
    #[serde(default,skip_serializing_if="std::ops::Not::not")]
    pub revision:bool,
    pub version: u32,
    #[serde(default)]
    pub files: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Manifest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predicate_cache: Option<PredicateCache>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub predicates: Vec<PredicateSchema>,
    pub id: String,
    #[serde(default)]
    pub version: u32,
    /// The question it answers.
    pub question: String,
    /// Which of the [`catalogue::GROUPS`] it stands in; one of its own if this
    /// is another word, and `own` if empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// Other words that people look for it by.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<String>,
    /// More about it, for whoever asks: the rules of a check, for example.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub details: String,
    #[serde(default)]
    pub params: Vec<Param>,
    /// The parameter that a value without a name is for, as in `analyze
    /// cycles src/db`; see [`Manifest::subject`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub subject: String,
    #[serde(default)]
    pub needs_history: bool,
    /// Which of `lines`, `facts`-derived data the analysis reads, for the docs.
    #[serde(default)]
    pub reads: Vec<String>,
    /// Reports of other analyses to have at hand, by a name of its own. This is
    /// how a plugin gets at everything that the project can answer.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub needs: std::collections::BTreeMap<String, Need>,
    /// Reports that include this one unless the project says otherwise, such
    /// as `review`, `problems` or `smells`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub part_of: Vec<String>,
}
impl Manifest {
    pub fn predicate(mut self, schema: PredicateSchema) -> Self { self.predicates.push(schema); self }
    pub fn new(id: &str, question: &str) -> Self {
        Manifest { predicate_cache: None, predicates: vec![], id: id.into(), version: 1, question: question.into(), group: String::new(), words: vec![], details: String::new(), params: vec![], subject: String::new(), needs_history: false, reads: vec![], needs: Default::default(), part_of: vec![] }
    }
    pub fn param(mut self, name: &str, help: &str, default: impl Into<Value>) -> Self {
        self.params.push(Param { name: name.into(), help: help.into(), default: default.into(), takes: Takes::Text });
        self
    }
    /// What the parameter declared last stands for.
    pub fn takes(mut self, t: Takes) -> Self {
        if let Some(p) = self.params.last_mut() { p.takes = t; }
        self
    }
    /// The parameter declared last is what the analysis is about.
    pub fn about(mut self) -> Self {
        self.subject = self.params.last().map_or(String::new(), |p| p.name.clone());
        self
    }
    /// What the analysis is about: as it says itself, or else a path, or the
    /// revision to compare with.
    pub fn subject(&self) -> Option<&Param> {
        let named = |n: &str| self.params.iter().find(|p| p.name == n);
        if self.subject.is_empty() { named("path").or_else(|| named("from")) } else { named(&self.subject) }
    }
    pub fn group(mut self, g: &str) -> Self {
        self.group = g.into();
        self
    }
    /// Other words for it, with commas between them.
    pub fn words(mut self, w: &str) -> Self {
        self.words = w.split(',').map(String::from).collect();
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
    pub measures: &'a [Arc<dyn ProjectMeasure>],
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
    /// Whoever does long work says here how far it is, and stops when told to.
    pub progress: &'a Progress,
    /// Asks what only a language's own tools know; see [`LanguageExtension`].
    pub ask_language: &'a (dyn Fn(&str, &str, Value) -> Result<Value> + Sync),
    /// Runs another analysis, for reports made of several.
    pub run: &'a (dyn Fn(&str, Value) -> Result<Report> + Sync),
    /// Symbols and files changed since a revision, up to another or to the
    /// working tree.
    pub changes: &'a (dyn Fn(&str, Option<&str>) -> Result<Changes> + Sync),
    /// Opens other files as a project of their own, set up like this one: an
    /// older version, or the examples of a rule. Files that are the same here
    /// are not read again. With the commit that they are from, the project
    /// knows its history up to that one; without, none.
    pub open: &'a (dyn Fn(OtherFiles, Option<&str>) -> Result<Arc<dyn Opened>> + Sync),
}
/// Paths in the project, and what is in them.
pub type OtherFiles = Vec<(String, Vec<u8>)>;
/// What to do in a project that is opened for it.
pub type Work = Box<dyn FnOnce(&AnalysisContext) -> Result<()> + Send>;
/// A project beside this one, for as long as someone holds it.
pub trait Opened: Send + Sync { fn ask(&self, work: Work) -> Result<()>; }
/// Opens these files with this configuration in memory, with what is known
/// already about the text of files. Whoever puts the modules together knows how.
pub type Opener = fn(OtherFiles, &toml_value::Config, Arc<dyn aperture_store_api::FactStore>, Option<(Arc<dyn Vcs>, &str)>) -> Result<Arc<dyn Opened>>;
/// Runs the analysis of this context in the version that it is about, if that is
/// not the present one.
pub type InItsVersion = fn(&AnalysisContext) -> Result<Option<Report>>;
#[derive(Clone, Debug, Default)]
pub struct Changes { pub files: Vec<aperture_store_api::FileChange>, pub symbols: Vec<SymbolChange>, /// What is as it was, in a file that moved.
    pub along: Vec<SymbolChange> }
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
    /// Names in it that come from elsewhere since it moved: `helper: util, now
    /// util2`. The same text may do something else.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rebound: Vec<String>,
    /// Cyclomatic complexity before and after; zero where it does not exist.
    pub complexity: (u32, u32),
    /// What was measured of it before, such as `cognitive`.
    #[serde(skip)]
    pub measured: Vec<(String, f64)>,
}
/// Functions of a file by name, with a hash of the code of each and one of its
/// text, which has comments and layout as well.
pub type Bodies = Vec<(String, u64, u64)>;
/// A pure, file-local computation. No filesystem, query or project context
/// is available to it. All owners of identical input share the same value.
pub struct FileProjection<'a> {
    pub schema: &'a PredicateSchema,
    pub producer_version: u32,
    pub params: &'a Params,
    pub compute: fn(&FileFacts, &Params) -> Value,
}
#[derive(Clone)]
pub struct FileEpoch {
    pub epoch: u64,
    /// Changed nodes, other nodes in their files (for containment), and
    /// both endpoints of added and removed import edges.
    pub affected: Option<Arc<std::collections::BTreeSet<NodeId>>>,
}
/// Independent, bounded namespaces for replaceable predicate entries.
/// The storage adapter alone decides how these map to physical keys.
#[derive(Clone,Copy)]
pub enum PredicateSlot { Batch(u8), Definition(u8) }
pub trait FactsView: Sync {
    /// A graph epoch is local to this engine. The optional change set is
    /// exhaustive only relative to the immediately preceding epoch.
    fn file_epoch(&self, _graph: &Arc<CodeGraph>) -> Option<FileEpoch> { None }
    /// Stable identity of the indexed inputs for this exact live graph.
    /// Historical snapshots and adapters without revision tracking opt out.
    fn graph_revision(&self, _graph: &Arc<CodeGraph>, _epoch: u64, _progress: &Progress) -> Result<Option<BlobId>> { Ok(None) }
    /// Transactional, bounded shards. Slot collisions are ordinary misses.
    fn predicate_shards(&self, _slot:PredicateSlot, shards:&[u8]) -> Result<Vec<Option<Vec<u8>>>> {
        Ok(vec![None;shards.len()])
    }
    fn publish_predicate(&self, _slot:PredicateSlot, _data:Vec<(u8,Vec<u8>)>) -> Result<()> { Ok(()) }
    fn materialize(&self, p: FileProjection<'_>, progress: &Progress) -> Result<PredicateBatch> {
        let mut rows = vec![];
        for path in self.paths() {
            progress.check()?;
            let facts = self.facts(&path).ok_or_else(|| Error::invalid(format!("missing indexed facts for {path}")))?;
            rows.push(Assertion::new(vec![path], (p.compute)(&facts, p.params)));
        }
        PredicateBatch::complete("indexed source files", rows).checked(p.schema)
    }
    fn paths(&self) -> Vec<String>;
    fn facts(&self, path: &str) -> Option<Arc<FileFacts>>;
    /// May the whole history be read now? Fails if someone should ask for it
    /// first, because it takes long and never was.
    fn may_read_history(&self) -> Result<()> { Ok(()) }
    /// It was read, down to the last version.
    fn history_was_read(&self) -> Result<()> { Ok(()) }
    /// Facts of earlier versions of a file, using the cache.
    fn historical(&self, path: &str, blobs: &[BlobId]) -> Result<Vec<Option<Arc<FileFacts>>>>;
    /// Only the functions in them: enough to tell which ones changed, and much
    /// less to keep and read. Any path of the same language will do.
    fn bodies(&self, path: &str, blobs: &[BlobId]) -> Result<Vec<Option<Bodies>>>;
    fn source(&self, path: &str) -> Option<String>;
    /// The same, and whether the index is about this very text.
    fn source_now(&self, path: &str) -> Option<(String, bool)>;
    /// A file of the project's folder whether the index holds it or not, such
    /// as a report, and when it was written.
    fn beside(&self, _path: &str) -> Option<(Vec<u8>, std::time::SystemTime)> { None }
    /// The folder of the project on this machine, if it has one.
    fn root(&self) -> Option<&std::path::Path> { None }
    /// When a file was last written.
    fn written(&self, _path: &str) -> Option<std::time::SystemTime> { None }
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
    /// See [`LanguageModule::semantics`]; of a language by its name.
    fn semantics(&self, _language: &str) -> &'static Semantics { &Semantics::DEFAULT }
    /// All that can be read, whether the project has any of it or not.
    fn languages(&self) -> Vec<&'static str> { vec![] }
    /// See [`LanguageModule::packages`]; those of all languages.
    fn packages(&self) -> Vec<Package> { vec![] }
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
    pub fn dispatch(&self) -> Result<Arc<Dispatch>> { self.kept("dispatch", || Ok(Dispatch::new(&*self.graph()?, &|l| self.files.semantics(l)))) }
    /// Tests paths against a glob or a directory; empty means everywhere.
    pub fn within(&self, p: &str) -> Result<impl Fn(&str) -> bool + use<>> { within(p) }
    /// Matches the shared `path` parameter: a glob or a directory. Generated
    /// code is excluded unless a file is named exactly.
    pub fn scope(&self) -> Result<impl Fn(&Node<'_>) -> bool + use<>> { self.scope_of(self.params.str("path")) }
    /// The same for another path; an empty one means the whole project.
    pub fn scope_of(&self, p: &str) -> Result<impl Fn(&Node<'_>) -> bool + use<>> {
        let (ok, p) = (self.within(p)?, p.trim_start_matches("./").to_string());
        Ok(move |n: &Node<'_>| ok(n.path()) && (n.path() == p || !is_generated(n)))
    }
}
/// Did a tool write the file that it is, or is in?
pub fn is_generated(n: &Node<'_>) -> bool { n.attrs().contains("\"generated\":true") }
/// Tests paths against a glob or a directory; empty means everywhere.
pub fn within(p: &str) -> Result<impl Fn(&str) -> bool + use<>> {
    let p = p.trim_end_matches('/').trim_start_matches("./").to_string();
    let g = globset::Glob::new(&p).map_err(|e| Error::invalid(format!("path: {e}")))?.compile_matcher();
    Ok(move |x: &str| p.is_empty() || p == "." || x == p || x.strip_prefix(&p).is_some_and(|r| r.starts_with('/')) || g.is_match(x))
}
/// What is measured of every function, for [`metric`].
pub const MEASURED: [&str; 5] = ["complexity", "cognitive", "nesting", "parameters", "lines"];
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

/// The request memo is shared by vocabulary aliases and raw predicate inspection.
/// The snapshot and trust boundary belong to the enclosing analysis context.
impl AnalysisContext<'_> {
    pub fn predicate(&self, name: &str, given: &serde_json::Map<String, Value>, old: bool) -> Result<Arc<PredicateBatch>> {
        let (producer, m, schema) = self.analyses.iter().find_map(|a| {
            let m = a.manifest();
            let schema = m.predicates.iter().find(|p| p.name == name)?.clone();
            Some((a,m,schema))
        }).ok_or_else(|| Error::invalid(format!("no predicate `{name}`; is its plugin trusted?")))?;
        if old && !producer.snapshot_safe(name) {
            return Err(Error::invalid(format!("`{name}` requires the current project")));
        }
        if m.needs_history && self.vcs.is_none_or(|v| !matches!(v.head(), Ok(Some(_)))) {
            return Err(Error::invalid(format!("{name} needs a Git repository with at least one commit")));
        }
        let mut values = self.config.defaults.get(&m.id).cloned().unwrap_or_default();
        values.extend(given.clone());
        let params = Params::build(&m, &values)?;
        let key = format!("predicate {name} v{} {}", schema.version, Value::Object(params.0.clone()));
        let make = || {
            self.progress.check()?;
            let cx = AnalysisContext { params, id: &m.id, nested: true, ..*self };
            let batch = producer.produce(&cx, &schema)?.checked(&schema)?;
            self.progress.check()?;
            Ok(batch)
        };
        if producer.graph_local(name) {
            (self.load_kept)()?.index.get(&key, make)
        } else {
            self.shared(&key, make)
        }
    }
}
pub trait Analysis: Send + Sync {
    /// A report and its query projections can share the same computation.
    fn produce(&self, _cx: &AnalysisContext, schema: &PredicateSchema) -> Result<PredicateBatch> {
        Err(Error::invalid(format!("no producer for {}", schema.name)))
    }
    /// Only native providers that can run entirely against a historical index.
    fn snapshot_safe(&self, _name: &str) -> bool { false }
    /// A pure graph predicate can reuse a validated batch until the graph changes.
    fn graph_local(&self, _name: &str) -> bool { false }
    fn import_filter(&self, _name: &str) -> Option<ImportFilter> { None }
    fn describe_scope(&self, _name:&str)->bool {false}
    fn manifest(&self) -> Manifest;
    fn run(&self, cx: &AnalysisContext) -> Result<Report>;
    /// Has the project configured what this needs? If not, reports leave it
    /// out.
    fn applies(&self, _config: &toml_value::Config) -> bool { true }
    /// Rules that it brings, for whoever knows how to check one; see
    /// [`AnalysisContext::rules`].
    fn rules(&self) -> &[toml_value::Rule] { &[] }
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
    fn run(&self, asked: &Asked) -> Result<Value>;
}
/// A question for a [`LanguageExtension`].
pub struct Asked<'a> {
    pub root: &'a std::path::Path,
    pub command: &'a str,
    pub params: Params,
    /// The files that the parameter `path` stands for, which may be a file, a
    /// directory or a glob.
    pub files: Vec<String>,
    pub limits: &'a Limits,
    pub progress: &'a Progress,
}

pub mod toml_value {
    //! Project configuration (`aperture.toml`).
    use serde::{Deserialize, Serialize};
    use std::collections::BTreeMap;
    #[derive(Clone, Debug, Default, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct Config {
        pub ignore: Vec<String>,
        /// Index a project that has no index at the first question, instead of
        /// asking for `aperture index`.
        pub auto_index: bool,
        pub store: Store,
        #[serde(rename = "layer")]
        pub layers: Vec<Layer>,
        pub layering: Layering,
        #[serde(rename = "plugin")]
        pub plugins: Vec<Plugin>,
        #[serde(rename = "rule")]
        pub rules: Vec<Rule>,
        /// Rules under one name, as an analysis.
        #[serde(rename = "check")]
        pub checks: Vec<Check>,
        /// Files that each hold one more such check, to share between projects.
        pub check_files: Vec<String>,
        #[serde(rename = "indexer")]
        pub indexers: Vec<IndexerConfig>,
        pub precise: Precise,
        /// What reports are made of, by report. A new name makes a new report.
        pub compose: BTreeMap<String, Compose>,
        /// Parameters that analyses take here unless told otherwise.
        pub defaults: BTreeMap<String, serde_json::Map<String, serde_json::Value>>,
        #[serde(rename = "signal")]
        pub signals: Vec<Signal>,
        #[serde(rename = "measure")]
        pub measures: Vec<Measure>,
        #[serde(rename = "fact")]
        pub facts: Vec<Fact>,
        #[serde(rename = "relation")]
        pub relations: Vec<ProjectRelation>,
        #[serde(rename = "derive")]
        pub derived: Vec<Derive>,
        /// SARIF files that other tools write, relative to the project.
        pub reports: Vec<String>,
        /// lcov files that say which lines ran in tests, relative to the
        /// project.
        pub coverage: Vec<String>,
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
    /// Counts what a query finds, to compare versions by it.
    #[derive(Clone, Debug, Default, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Measure {
        pub id: String,
        #[serde(default)]
        pub label: String,
        pub query: String,
        /// lower or higher, if one of them is an improvement
        #[serde(default)]
        pub better: String,
    }
    /// A named query, optionally counting the distinct targets per source.
    #[derive(Clone, Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Derive {
        pub word: String,
        pub query: String,
        #[serde(default)]
        pub count: bool,
    }
    /// A directed relationship projected from two columns of an analysis table.
    #[derive(Clone, Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct ProjectRelation {
        pub word: String,
        #[serde(default)]
        pub predicate: String,
        #[serde(default)]
        pub from: String,
        #[serde(default)]
        pub to: String,
        #[serde(default)]
        pub analysis: String,
        #[serde(default)]
        pub source: String,
        #[serde(default)]
        pub target: String,
        #[serde(default)]
        pub params: serde_json::Map<String, serde_json::Value>,
    }
    /// Makes a property in the query language of what an analysis ranks.
    #[derive(Clone, Debug, Default, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Fact {
        pub word: String,
        #[serde(default)]
        pub predicate: String,
        /// file or function
        #[serde(default)]
        pub of: String,
        /// number or text
        #[serde(rename = "type")]
        #[serde(default)]
        pub sort: String,
        #[serde(default)]
        pub analysis: String,
        #[serde(default)]
        pub params: serde_json::Map<String, serde_json::Value>,
        /// Which of the `extra` values of an item it is; without it, the value
        /// that the analysis ranks by.
        #[serde(default)]
        pub field: String,
        /// The value of whatever the analysis does not list. Without it that is
        /// unknown, and may match.
        #[serde(default)]
        pub otherwise: Option<serde_json::Value>,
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
    /// Rules that answer one question together: `analyze ID`.
    #[derive(Clone, Debug, Default, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Check {
        pub id: String,
        pub question: String,
        /// See [`super::Manifest::group`].
        #[serde(default)]
        pub group: String,
        /// Other words for it, to be found by.
        #[serde(default)]
        pub words: Vec<String>,
        /// Reports that include it, such as `problems`.
        #[serde(default)]
        pub part_of: Vec<String>,
        #[serde(rename = "rule")]
        pub rules: Vec<Rule>,
    }
    /// Code to try a rule on. What it must find ends in the comment `found`;
    /// it must find nothing else.
    #[derive(Clone, Debug, Default, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Example {
        /// Its name says the language, and has to be within the rule's `paths`.
        pub file: String,
        pub code: String,
    }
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
        /// So many are fine; `budgets` tells when there are more.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub at_most: Option<u64>,
        /// Leave out what is only possibly so, instead of marking it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub certain: bool,
        #[serde(default, rename = "example", skip_serializing_if = "Vec::is_empty")]
        pub examples: Vec<Example>,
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
        /// Where the index is kept: `project` (the default), in
        /// `.aperture/index`, or `cache`, in the user's own cache directory. A
        /// word and never a path: what is cloned must not choose where to write.
        pub index: String,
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
