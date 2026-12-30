//! The assembled library: the one place that names concrete modules.
//!
//! ```no_run
//! let ap = aperture_lib::Aperture::open(".", Default::default())?;
//! ap.refresh()?;
//! let hits = ap.search("parse config", &[], 10)?;
//! # Ok::<(), aperture_lib::model::Error>(())
//! ```

mod beside;
#[cfg(feature = "ladybug")]
mod cypher;
pub mod fronts;

pub use aperture_engine as engine;
pub use aperture_model as model;
pub use aperture_annotations::{self as annotations, Annotations};
pub use aperture_versions::{self as versions, History};
pub use aperture_sidecar as sidecar;
pub use aperture_module_api as module_api;
pub use aperture_store_api as store_api;

use aperture_engine::{Engine, Modules, Stores};
use aperture_model::*;
use aperture_module_api::toml_value::Config;
use aperture_store_memory as memory;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Keep the index in memory and write nothing except annotations.
    pub ephemeral: bool,
    /// Run plugins and compilers that the project itself names. Off by
    /// default: opening a stranger's repository must not run its programs.
    pub trust_project: bool,
    /// Read the configuration from here instead of `aperture.toml`.
    pub config: Option<Config>,
}

/// An open project. Dereferences to the engine for every query.
pub struct Aperture { engine: Engine, pub warnings: Vec<String> }
impl Aperture {
    pub fn annotations(&self) -> Annotations<'_> { Annotations(&self.engine) }
    pub fn history(&self) -> History<'_> { History(&self.engine) }
}
impl std::ops::Deref for Aperture {
    type Target = Engine;
    fn deref(&self) -> &Engine { &self.engine }
}

pub fn read_config(root: &Path) -> Result<Config> {
    match std::fs::read_to_string(root.join("aperture.toml")) {
        Ok(s) => {
            let mut c: Config = toml::from_str(&s).map_err(|e| Error::invalid(format!("aperture.toml: {e}")))?;
            for f in std::mem::take(&mut c.check_files) {
                let t = std::fs::read_to_string(root.join(&f)).map_err(|e| Error::invalid(format!("check_files: {f}: {e}")))?;
                c.checks.push(aperture_analysis_checks::read(&t).map_err(|e| Error::invalid(format!("{f}: {e}")))?);
                c.check_files.push(f);
            }
            Ok(c)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Err(e) => Err(e.into()),
    }
}
/// What the configuration is written in: change any of it, and the project has
/// to be opened again.
pub fn config_text(root: &Path) -> Option<Vec<u8>> {
    let mut all = std::fs::read(root.join("aperture.toml")).ok()?;
    let more = std::str::from_utf8(&all).ok().and_then(|t| toml::from_str::<Config>(t).ok()).map_or(vec![], |c| c.check_files);
    for f in more { all.push(0); all.extend(std::fs::read(root.join(f)).unwrap_or_default()); }
    Some(all)
}
/// The nearest directory above `from` that looks like a project.
pub fn find_root(from: &Path) -> PathBuf {
    let from = from.canonicalize().unwrap_or_else(|_| from.into());
    from.ancestors().find(|d| d.join("aperture.toml").exists() || d.join(".aperture").is_dir() || d.join(".git").exists()).unwrap_or(&from).to_path_buf()
}
/// Where the index of a project is; see [`toml_value::Store::index`](module_api::toml_value::Store).
pub fn index_dir(root: &Path, c: &Config) -> Result<PathBuf> {
    match c.store.index.as_str() {
        "" | "project" => Ok(root.join(".aperture/index")),
        "cache" => {
            let home = |p: &str| Some(PathBuf::from(std::env::var_os("HOME").filter(|h| !h.is_empty())?).join(p));
            let base = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| home(if cfg!(target_os = "macos") { "Library/Caches" } else { ".cache" })).ok_or_else(|| Error::invalid("neither HOME nor XDG_CACHE_HOME is set, so there is no cache directory for the index"))?;
            // The name is for people who look into the directory.
            let name: String = root.file_name().map(|n| n.to_string_lossy().chars().filter(|c| c.is_alphanumeric() || "-_.".contains(*c)).take(40).collect()).unwrap_or_default();
            Ok(base.join(format!("aperture/{name}-{:016x}", stable_hash(root.as_os_str().as_encoded_bytes()))))
        }
        x => Err(Error::invalid(format!("[store] index = \"{x}\": use `project` or `cache`; it is a word and not a path, so that a cloned project cannot choose where to write"))),
    }
}

/// The query language on one page, with the words that the project adds.
pub fn query_page(c: &Config) -> String {
    let mut all = query_words();
    let mut m = modules();
    register_predicates(&mut m);
    let mut c = c.clone();
    if !c.plugins.is_empty() { restrict(&m, &mut c, &mut vec![]); }
    if let Err(e) = aperture_query::vocabulary::registry::extend(&mut all, &m.analyses, &c) { return e.to_string(); }
    aperture_query::ask::page(&aperture_query::vocabulary::words(&all))
}
/// What the query language can speak of. Embedders can add to it.
pub fn query_words() -> Vec<Arc<dyn aperture_query::vocabulary::Supplier>> {
    let mut all = aperture_query::vocabulary::suppliers();
    all.extend(aperture_query_flow::suppliers());
    all.push(Arc::new(Extensions(languages().iter().flat_map(|l| l.extensions()).copied().collect())));
    all
}
/// Tells the query language which files there are.
struct Extensions(Vec<&'static str>);
impl aperture_query::vocabulary::Supplier for Extensions {
    fn words(&self) -> aperture_query::words::Words { aperture_query::words::Words { extensions: self.0.clone(), ..Default::default() } }
    fn relations<'a>(&self, _: &'a aperture_query::vocabulary::Setting<'a>, _: &mut aperture_query::relation::Database<'a>) {}
}

pub use aperture_analysis_reported::read as read_sarif;
pub use aperture_model::date;
fn ask() -> aperture_query::Ask { aperture_query::Ask { suppliers: query_words() } }

/// Every built-in language.
pub fn languages() -> Vec<Arc<dyn aperture_module_api::LanguageModule>> { vec![Arc::new(aperture_lang_typescript::TypeScript), Arc::new(aperture_lang_rust::Rust), Arc::new(aperture_lang_python::Python), Arc::new(aperture_lang_go::Go), Arc::new(aperture_lang_css::Css)] }
/// Every built-in module. Embedders can add to or remove from the result.
pub fn modules() -> Modules {
    use aperture_analysis_centrality as centrality;
    use aperture_analysis_dependencies as deps;
    use aperture_analysis_history as history;
    use aperture_analysis_inventory as inventory;
    use aperture_analysis_layering as layering;
    use aperture_analysis_similarity as similarity;
    use aperture_analysis_review as review;
    use aperture_analysis_risk as risk;
    use aperture_analysis_structure as structure;
    Modules {
        languages: languages(),
        syntax: vec![Arc::new(aperture_analysis_complexity::ComplexityMetrics), Arc::new(aperture_analysis_allocation::AllocationSites)],
        views: vec![Arc::new(aperture_view_scip::Scip), Arc::new(aperture_view_stack_graphs::StackGraphs)],
        analyses: vec![
            Arc::new(inventory::Inventory), Arc::new(deps::Dependencies), Arc::new(deps::Cycles), Arc::new(deps::Coupling), Arc::new(deps::Connection), Arc::new(layering::Layering), Arc::new(layering::InferLayers),
            Arc::new(centrality::Centrality), Arc::new(centrality::CallCount), Arc::new(centrality::Impact), Arc::new(aperture_analysis_complexity::Complexity), Arc::new(aperture_analysis_allocation::Allocation),
            Arc::new(centrality::Map), Arc::new(structure::Communities), Arc::new(structure::Architecture), Arc::new(structure::Bridges), Arc::new(structure::Smells),
            Arc::new(structure::DirectoryCycles), Arc::new(structure::HubFiles), Arc::new(structure::HubDirectories), Arc::new(structure::UnstableDependencies), Arc::new(structure::LargeDirectories),
            Arc::new(aperture_analysis_pattern::Find), Arc::new(aperture_analysis_checks::Rules), Arc::new(aperture_analysis_checks::Budgets), Arc::new(aperture_analysis_pattern::PatternRules), Arc::new(aperture_query::QueryRules { ask: ask() }), Arc::new(aperture_analysis_reported::Reported), Arc::new(similarity::Similar), Arc::new(similarity::Clones), Arc::new(similarity::CopiedPassages), Arc::new(history::Hotspots), Arc::new(history::CoChange), Arc::new(history::Ownership), Arc::new(history::Trend), Arc::new(risk::Risk), Arc::new(risk::Signals), Arc::new(history::FunctionHotspots), Arc::new(history::BugOrigins),
            Arc::new(aperture_analysis_checks::ready("resource-leaks")), Arc::new(aperture_analysis_checks::ready("stale-abort-check")), Arc::new(aperture_analysis_compiler::FloatingPromises), Arc::new(aperture_analysis_parameters::ConstantParameters),
            // Reports list their parts in this order.
            Arc::new(review::Review), Arc::new(risk::ChangeRisk), Arc::new(aperture_analysis_measures::Measures), Arc::new(review::ChangedSymbols), Arc::new(review::ApiChanges), Arc::new(review::Problems), Arc::new(review::ChangeReach), Arc::new(review::AffectedTests), Arc::new(review::UntestedChanges), Arc::new(review::UnrunChanges), Arc::new(review::ComplexityChanged), Arc::new(review::ImportsChanged), Arc::new(review::ReachGrew), Arc::new(review::CopiesRemoved), Arc::new(review::LostUses), Arc::new(aperture_analysis_behaviour::LostBehaviour), Arc::new(history::LeftOut),
            Arc::new(review::ComplexityGrew), Arc::new(review::NewCopies), Arc::new(review::MergeConflicts),
            Arc::new(review::Untested), Arc::new(inventory::Unused), Arc::new(inventory::Markers), Arc::new(inventory::Doctor),
            Arc::new(ask()),
        ],
        file_signals: risk::files::all(),
        change_signals: risk::changes::all(),
        measures: [aperture_analysis_complexity::measures(), deps::measures(), aperture_analysis_similarity::measures(), inventory::measures()].concat(),
        renderers: aperture_render::all(),
        // Added on opening a trusted project.
        extensions: vec![],
        indexers: vec![],
        limits: limits(),
        open: Some(beside::open),
        in_its_version: Some(aperture_core::past::in_its_version),
        texts: vec![Arc::new(aperture_annotations::Searched)],
        changes: Some(aperture_versions::changes),
    }
}
/// What `[limits]` can set, collected from every crate that declares some.
pub fn limits() -> Vec<&'static Limit> {
    let mut all: Vec<&Limit> = [
        &[&aperture_model::limits::MEMORY][..],
        aperture_engine::LIMITS, aperture_versions::LIMITS, aperture_module_api::LIMITS, aperture_syntax_kit::LIMITS, aperture_flow::LIMITS, aperture_query_flow::LIMITS, aperture_query::LIMITS,
        aperture_core::LIMITS, aperture_analysis_structure::LIMITS, aperture_analysis_dependencies::LIMITS, aperture_analysis_complexity::LIMITS,
        aperture_lang_typescript_compiler::LIMITS, aperture_watch::LIMITS,
        #[cfg(feature = "mapped")] aperture_store_mapped::LIMITS,
        #[cfg(feature = "arcadedb")] aperture_store_arcadedb::LIMITS,
        fronts::LIMITS,
    ].concat();
    all.sort_by_key(|l| l.name);
    all
}
fn register_predicates(m: &mut Modules) {
    let schemas = m.languages.iter().flat_map(|l| l.predicates()).collect();
    m.analyses.push(Arc::new(aperture_query::predicates::Predicates(schemas)));
}

fn restrict(m: &Modules, c: &mut Config, warnings: &mut Vec<String>) {
    aperture_query::vocabulary::registry::restrict_to_loaded(query_words(), &m.analyses, c, warnings);
}

/// Add the signals and reports that a project defines in `aperture.toml`.
fn configure(m: &mut Modules, c: &Config) -> Result<()> {
    for s in &c.signals {
        let x = Arc::new(aperture_analysis_risk::Custom::new(s.clone())?);
        let taken = if x.of_files() { m.file_signals.iter().any(|y| y.info().id == s.id) } else { m.change_signals.iter().any(|y| y.info().id == s.id) };
        if taken { return Err(Error::invalid(format!("[[signal]] {}: a signal of this name exists", s.id))); }
        if x.of_files() { m.file_signals.push(x); } else { m.change_signals.push(x); }
    }
    for x in &c.measures {
        if m.measures.iter().any(|y| y.info(&c.limits).id == x.id) { return Err(Error::invalid(format!("[[measure]] {}: a measure of this name exists", x.id))); }
        m.measures.push(Arc::new(aperture_analysis_measures::Counted::new(x.clone())?));
    }
    aperture_query::vocabulary::registry::extend(&mut query_words(), &m.analyses, c)?;
    for x in &c.checks {
        if m.analyses.iter().any(|a| a.manifest().id == x.id) { return Err(Error::invalid(format!("check {}: an analysis of this name exists", x.id))); }
        m.analyses.push(Arc::new(aperture_analysis_checks::Check::new(x.clone())?));
    }
    for (id, x) in &c.compose {
        if m.analyses.iter().any(|a| a.manifest().id == *id) { continue; }
        if x.parts.is_none() && x.add.is_empty() { return Err(Error::invalid(format!("[compose.{id}]: no report has this name; to define one, list its `parts`"))); }
        m.analyses.push(Arc::new(aperture_analysis_compose::Custom::new(id, x)));
    }
    if let Some(id) = c.defaults.keys().find(|id| !m.analyses.iter().any(|a| a.manifest().id == **id)) { return Err(Error::invalid(format!("[defaults.{id}]: no analysis has this name"))); }
    Ok(())
}
pub fn memory_stores(root: &Path) -> Stores {
    Stores {
        graph: Arc::new(memory::MemoryGraph::default()), text: Arc::new(memory::MemoryText::default()), facts: Arc::new(memory::MemoryFacts::default()), aside: Arc::new(store_api::AtHand), metrics: Some(Arc::new(memory::MemoryMetrics::default())),
        annotations: Arc::new(aperture_store_files::FileAnnotations::new(root.join(".aperture/annotations"))), vcs: aperture_vcs_git::Git::open(root).map(|g| Arc::new(g) as _),
    }
}
/// The stores the configuration asks for.
pub fn stores(root: &Path, c: &Config) -> Result<Stores> {
    let dir = index_dir(root, c)?;
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join(".gitignore"), "*\n")?;
    let mut s = memory_stores(root);
    // One store lost while another believes the project is indexed would
    // answer "nothing found" for ever.
    let mut parts = vec![];
    match c.store.graph.as_str() { "" | "mapped" => parts.push("sheet/CURRENT"), "ladybug" => parts.push("graph/CURRENT"), "arcadedb" => parts.push("arcadedb.graph"), _ => {} }
    match c.store.text.as_str() { "" | "tantivy" => parts.push("text/meta.json"), "arcadedb" => parts.push("arcadedb.text"), _ => {} }
    if c.store.graph != "memory" && c.store.text != "memory" { parts.push("facts.redb"); }
    let there = parts.iter().filter(|p| dir.join(p).exists()).count();
    if there != 0 && there != parts.len() { return Err(Error::backend("index", "a part is missing, or the configured stores changed")); }
    let unknown = |what: &str, n: &str| Error::invalid(format!("[store] {what} = \"{n}\" is unknown or not built in"));
    #[cfg(feature = "arcadedb")]
    let arcade = |mark: &str| -> Result<_> { Ok((aperture_store_arcadedb::Server::from_env()?.limited(&c.limits), remote_name(&dir)?, !dir.join(mark).exists())) };
    match c.store.graph.as_str() {
        #[cfg(feature = "arcadedb")]
        "arcadedb" => {
            let (server, name, new) = arcade("arcadedb.graph")?;
            s.graph = Arc::new(aperture_store_arcadedb::ArcadeGraph::open(&server, &name, new)?);
            std::fs::write(dir.join("arcadedb.graph"), "")?;
        }
        #[cfg(feature = "mapped")]
        "" | "mapped" => {
            s.graph = Arc::new(aperture_store_mapped::MappedGraph::open(&dir.join("sheet"), &c.limits)?);
            s.aside = Arc::new(aperture_store_mapped::Nameless::new(dir.join("sheet")));
            #[cfg(feature = "ladybug")]
            { s.graph = Arc::new(cypher::Cypher::over(s.graph, dir.join("graph"), c.limits.clone())); }
        }
        #[cfg(feature = "ladybug")]
        "ladybug" => s.graph = Arc::new(aperture_store_ladybug::LadybugGraph::open(&dir.join("graph"), &c.limits)?),
        "memory" => {}
        n => return Err(unknown("graph", n)),
    }
    match c.store.text.as_str() {
        #[cfg(feature = "arcadedb")]
        "arcadedb" => {
            let (server, name, new) = arcade("arcadedb.text")?;
            s.text = Arc::new(aperture_store_arcadedb::ArcadeText::open(&server, &name, new)?);
            std::fs::write(dir.join("arcadedb.text"), "")?;
        }
        #[cfg(feature = "tantivy")]
        "" | "tantivy" => s.text = Arc::new(aperture_store_tantivy::TantivyText::open(&dir.join("text"), &c.limits)?),
        "memory" => {}
        n => return Err(unknown("text", n)),
    }
    match c.store.metrics.as_str() {
        #[cfg(feature = "tsink")]
        "" | "tsink" => s.metrics = Some(Arc::new(aperture_store_tsink::TsinkMetrics::open(&dir.join("metrics"))?)),
        #[cfg(feature = "duckdb")]
        "duckdb" => s.metrics = Some(Arc::new(aperture_store_duckdb::DuckMetrics::open(&dir.join("metrics.duckdb"))?)),
        "memory" => {}
        n => return Err(unknown("metrics", n)),
    }
    // A store that forgets on exit must be refilled, so the manifest that
    // says "already indexed" has to forget with it.
    #[cfg(feature = "redb")]
    if c.store.graph != "memory" && c.store.text != "memory" { s.facts = Arc::new(aperture_store_redb::RedbFacts::open(&dir.join("facts.redb"), &c.limits)?); }
    Ok(s)
}

/// What this index is called on a server that several may share.
#[cfg(feature = "arcadedb")]
fn remote_name(dir: &Path) -> Result<String> {
    let f = dir.join("remote-name");
    let good = |n: &str| n.len() == 41 && n.starts_with("aperture_") && n[9..].bytes().all(|b| b.is_ascii_hexdigit());
    if let Ok(n) = std::fs::read_to_string(&f) && good(&n) { return Ok(n); }
    use std::hash::{BuildHasher, RandomState};
    let n = format!("aperture_{:016x}{:016x}", RandomState::new().hash_one(1), RandomState::new().hash_one(2));
    std::fs::write(&f, &n)?;
    Ok(n)
}

/// Remove what can be rebuilt, keeping the lock this process may hold and
/// the name under which a server knows this index.
fn clear_index(dir: &Path) -> Result<()> {
    for f in std::fs::read_dir(dir)? {
        let f = f?;
        if f.file_name() == "lock" || f.file_name() == "remote-name" { continue; }
        if f.file_type()?.is_dir() { std::fs::remove_dir_all(f.path())?; } else { std::fs::remove_file(f.path())?; }
    }
    Ok(())
}

impl Aperture {
    pub fn open(root: impl AsRef<Path>, o: Options) -> Result<Self> {
        let root = root.as_ref().canonicalize().map_err(|e| Error::invalid(format!("{}: {e}", root.as_ref().display())))?;
        let mut config = match o.config { Some(c) => c, None => read_config(&root)? };
        let mut warnings = vec![];
        let mut m = modules();
        register_predicates(&mut m);
        m.extensions.push(Arc::new(aperture_lang_typescript_compiler::Compiler { trusted: o.trust_project }));
        if o.trust_project {
            m.indexers = aperture_view_indexers::all(&config.indexers);
        }
        if !config.plugins.is_empty() && !o.trust_project {
            warnings.push(format!("{} plugins in aperture.toml were not loaded because this project is not trusted; review them, then run `aperture trust`", config.plugins.len()));
        } else {
            for p in &config.plugins {
                match aperture_plugin_host::External::load(&root, p.clone()) {
                    Ok(x) => {
                        let id = aperture_module_api::Analysis::manifest(&x).id;
                        if m.analyses.iter().any(|a| a.manifest().id == id) { warnings.push(format!("plugin {} was skipped: an analysis named `{id}` exists", p.name)); } else { m.analyses.push(Arc::new(x)); }
                    }
                    Err(e) => warnings.push(e.to_string()),
                }
            }
        }
        if !warnings.is_empty() { restrict(&m, &mut config, &mut warnings); }
        configure(&mut m, &config)?;
        let s = if o.ephemeral { memory_stores(&root) } else {
            match stores(&root, &config) {
                // Everything here can be computed again; notes live elsewhere.
                Err(e @ Error::Backend { .. }) => {
                    clear_index(&index_dir(&root, &config)?)?;
                    let s = stores(&root, &config)?;
                    warnings.push(format!("the index cannot be used as it is and is being rebuilt; import precise indexes and run `backfill` again if you used them ({e})"));
                    s
                }
                s => s?,
            }
        };
        Ok(Aperture { engine: Engine::new(root, config, m, s)?, warnings })
    }
    /// See [`index_dir`].
    pub fn index_dir(&self) -> Result<PathBuf> { index_dir(self.root(), self.config()) }
    /// Follow file events from now on. Optional: without it every refresh
    /// walks the project.
    pub fn watch_files(&self) -> Result<()> {
        // Markers have to be among the files that are watched.
        let (dir, git) = (self.index_dir()?, self.root().join(".git"));
        let d = if dir.starts_with(self.root()) { dir } else if git.is_dir() { git.join("aperture") } else { return Err(Error::invalid("the index is outside the project, and there is no .git directory for the markers that watching needs")) };
        std::fs::create_dir_all(&d)?;
        self.engine.watch(Arc::new(aperture_watch::FileWatcher::start(self.root(), &d, &self.config().limits)?));
        Ok(())
    }
    /// Assemble from chosen parts.
    pub fn with(root: impl AsRef<Path>, config: Config, m: Modules, s: Stores) -> Result<Self> {
        Self::assemble(root.as_ref(), config, m, s, false)
    }
    fn assemble(root: &Path, mut config: Config, mut m: Modules, s: Stores, snapshot: bool) -> Result<Self> {
        register_predicates(&mut m);
        if m.analyses.iter().filter(|a|a.manifest().id=="predicates").count()!=1 {return Err(Error::invalid("the analysis name `predicates` is reserved"));}
        if snapshot { restrict(&m, &mut config, &mut vec![]); }
        configure(&mut m, &config)?;
        Ok(Aperture { engine: Engine::new(root, config, m, s)?, warnings: vec![] })
    }
}
