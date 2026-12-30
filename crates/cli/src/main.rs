//! Command line front end. Prints JSON unless another format is asked for.

use aperture_lib::model::{Error, Report, Severity, Shape, Progress};
use aperture_service::{Client, Reply, Request, to_report};
use clap::{Args, CommandFactory, Parser, Subcommand};
use serde_json::{Map, Value, json};
use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

/// Indexing frees large pieces all the time. This allocator gives them back at
/// once when told to, with less work than the system's own needs to keep them.
#[cfg(unix)]
#[global_allocator]
static ALLOCATOR: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;
#[cfg(unix)]
#[unsafe(export_name = "_rjem_malloc_conf")]
pub static ALLOCATOR_SETTINGS: &[u8; 48] = b"dirty_decay_ms:0,muzzy_decay_ms:0,narenas:8\0\0\0\0\0";

#[derive(Parser)]
#[command(name = "aperture", version, about = "Code intelligence for people and agents", before_help = START, after_help = "A TARGET is a symbol name (Type.method), path#Name, path:line[:column], or an id from an earlier answer.\nExit codes: 0 success, 1 failure, 2 usage, 3 not found, 4 findings with --check.")]
struct Cli {
    /// Project directory; found from the current one by default
    #[arg(short = 'C', long, global = true)]
    root: Option<PathBuf>,
    /// json, text, compact, markdown, csv, mermaid, dot, svg or sarif; json
    /// unless given, and compact for `ask`
    #[arg(short, long, global = true)]
    format: Option<String>,
    /// Print only the data, without the envelope
    #[arg(long, global = true)]
    bare: bool,
    #[arg(short = 'n', long, global = true)]
    limit: Option<u64>,
    #[arg(long, global = true)]
    cursor: Option<String>,
    /// Keep the index in memory; write nothing to the project except annotations
    #[arg(long, global = true)]
    ephemeral: bool,
    /// Index a project that has no index yet, however long that takes; `auto_index = true` in aperture.toml does the same
    #[arg(long, global = true)]
    auto_index: bool,
    /// Allow this project's plugins and compilers for this run
    #[arg(long, global = true)]
    trust: bool,
    #[command(subcommand)]
    cmd: Cmd,
}
#[derive(Args)]
struct T { target: String }
#[derive(Subcommand)]
enum Cmd {
    /// Index the code and its history, once per project; --rebuild starts over from cached facts. Later commands keep the index up to date
    Index { #[arg(long)] rebuild: bool },
    /// What is indexed, and how precisely
    Status,
    /// Every limit that [limits] in aperture.toml can set, and what it is now
    Limits,
    /// Definitions of a file, or exported ones of a directory
    Outline { #[arg(default_value = "")] path: String },
    /// List symbols by name, kind and place
    Symbols { name: Option<String>, #[arg(short, long)] kind: Option<String>, #[arg(short, long)] path: Option<String>, #[arg(long)] exported: bool },
    /// Everything known about one symbol
    Symbol(T),
    /// Source of a symbol, file or path:start-end
    Read(T),
    /// Regular expression search in current files
    Grep { pattern: String, #[arg(short, long)] ignore_case: bool, #[arg(short = 'F', long)] literal: bool, #[arg(short, long)] glob: Vec<String>, #[arg(short = 'U', long, default_value_t = 0)] context: u64 },
    /// Ranked word search over symbols, comments, files and annotations
    Search { query: String, #[arg(short, long)] kind: Vec<String> },
    /// Code shaped like a snippet (- reads it from standard input) or like a symbol
    Similar { #[arg(long)] snippet: Option<String>, #[arg(short, long)] language: Option<String>, #[arg(long)] target: Option<String>, #[arg(long)] threshold: Option<f64>, #[arg(short, long)] path: Option<String> },
    /// Search by example: $X is any one part, $$$ any number, as in 'if ($A) { return $B }'
    Pattern { pattern: String, /// Every language of the project in which it is code, if not given
        #[arg(short, long)] language: Option<String>, #[arg(short, long)] path: Option<String>, /// Only inside code like this
        #[arg(long)] inside: Option<String>, #[arg(long)] not_inside: Option<String>, /// Only if it contains code like this
        #[arg(long)] has: Option<String>, #[arg(long)] not_has: Option<String> },
    /// Definition of what is at path:line:column
    Goto { at: String },
    /// Uses of a symbol
    Refs { target: String, #[arg(long, default_value = "best")] policy: String, #[arg(short, long)] kind: Vec<String> },
    /// Functions that call a symbol, level by level
    Callers { target: String, #[arg(short, long, default_value_t = 1)] depth: u32 },
    /// Functions a symbol calls, level by level
    Callees { target: String, #[arg(short, long, default_value_t = 1)] depth: u32 },
    /// Files and packages a file imports, or with --reverse its importers; of a directory, what it uses, and of two, through which names
    Deps { target: String, on: Option<String>, #[arg(short, long)] reverse: bool, #[arg(short, long, default_value_t = 1)] depth: u32, #[arg(short, long)] mechanism: Option<String>, #[arg(long)] tests: bool },
    /// Comments of a file, range or symbol; everything without a target
    Comments { #[arg(default_value = "")] target: String, #[arg(short, long)] marker: Option<String> },
    /// Attach a note to a symbol, file, range, or the project (.)
    Annotate { target: String, #[arg(short, long)] kind: String, body: String, #[arg(long)] data: Option<String>, #[arg(long)] author: Option<String> },
    /// Find notes and whether the code changed since
    Annotations { target: Option<String>, #[arg(short, long)] kind: Option<String>, #[arg(short, long)] status: Option<String>, #[arg(long, conflicts_with_all = ["confirm", "plan"])] remove: Option<String>, #[arg(long)] confirm: Option<String>, #[arg(long)] plan: Option<String> },
    /// Commits that changed a symbol, through renames and moves
    History(T),
    /// Commits of a file or the project
    Log { #[arg(default_value = "")] path: String },
    /// Who wrote a symbol, file or range
    Blame(T),
    /// Symbols added, removed, moved or edited since a revision, as a plain
    /// list; `review` says what the change means
    Diff { from: String, to: Option<String>, /// Only what was added, removed, moved, renamed, or changed its signature, or was only modified, as in `--only moved,renamed`. With `--path`, what moved out of there counts as removed, too, and what moved in as added
        #[arg(long)] only: Option<String>, /// Only this kind, such as function, method, struct or file. A file that moved is one row, unless this asks for what is in it
        #[arg(short, long)] kind: Option<String>, /// Only in this directory, file or glob, now or before
        #[arg(short, long)] path: Option<String> },
    /// What a reviewer should know about a change: risk, what it breaks and
    /// reaches, tests to run, and what it left out
    Review { /// Compare with the point where work left this revision, such as main; without it, uncommitted changes or the last commit
        from: Option<String>, /// Up to this revision instead of the files as they are now
        to: Option<String>, /// Only this part, or a part of a part, such as affected-tests, api-changes or new-copies
        #[arg(long)] only: Option<String>, /// Exit with 4 if there are warnings or errors
        #[arg(long)] check: bool },
    /// The most important definitions, or those around some code
    Map { /// Files, directories or symbols you work on
        focus: Vec<String>, /// About how many tokens the answer may take
        #[arg(short, long, default_value_t = 2000)] budget: u64, #[arg(short, long)] path: Option<String> },
    /// Record metrics for past commits, for `analyze trend`
    Backfill { #[arg(long, default_value_t = 1000)] commits: u64 },
    /// Ready-made answers about structure, quality, tests, bugs, owners and
    /// changes; without a name, list them all. `analyze NAME --help` says what
    /// one takes
    #[command(disable_help_flag = true)]
    Analyze { /// What this command or one analysis takes
        #[arg(short, long)] help: bool,
        /// Its name, or words that say what you look for
        analysis: Option<String>, /// What it is about, such as a directory, then name=value
        params: Vec<String>, /// Exit with 4 if there are warnings or errors; notes do not count
        #[arg(long)] check: bool },
    /// Whatever has no ready-made answer: code picked by its properties, or how
    /// one thing reaches another, in Aperture's own query language
    /// (experimental). Without a query, explain it. `-` reads the query from standard input
    Ask { query: Vec<String>, /// List the steps taken
        #[arg(long)] explain: bool },
    /// Add facts from a SCIP index
    Import { file: PathBuf, /// scip, or stack-graphs for the output of aperture-stack-graphs
        #[arg(long, default_value = "scip")] view: String,
        /// The directory that its paths are in, for an index of a part of the project
        #[arg(long, default_value = "")] prefix: String },
    /// Run the installed precise indexers (rust-analyzer, scip-typescript,
    /// scip-python, scip-go) now. Servers do this by themselves
    Precise,
    /// Read-only query in the graph store's own language
    Query { query: String },
    /// Language-specific commands, such as TypeScript types
    Lang { language: Option<String>, command: Option<String>, params: Vec<String> },
    /// Let this project run the plugins, compilers and indexers it uses
    Trust { #[arg(long)] revoke: bool },
    /// Answer agents over standard input and output (Model Context Protocol)
    Mcp,
    /// Keep the index open for other processes
    Serve,
}

fn pairs(v: &[String]) -> Result<Map<String, Value>, Error> {
    v.iter().map(|p| p.split_once('=').map(|(k, v)| (k.replace('-', "_"), Value::from(v))).ok_or_else(|| Error::invalid(format!("`{p}` is not name=value")))).collect()
}
/// Relative paths mean relative to where the user stands.
fn from_here(root: &std::path::Path, t: &str) -> String {
    let (head, tail) = t.find([':', '#']).map_or((t, ""), |i| t.split_at(i));
    if head.is_empty() || root.join(head).exists() && !std::path::Path::new(head).is_absolute() { return t.into(); }
    std::path::absolute(head).ok().filter(|p| p.exists()).and_then(|p| p.canonicalize().ok()).and_then(|p| p.strip_prefix(root).ok().map(|p| format!("{}{tail}", p.display()))).unwrap_or_else(|| t.into())
}

/// Work that takes longer than this gets a line on the terminal.
const PATIENCE: Duration = Duration::from_secs(2);
const LOG_AFTER: Duration = Duration::from_secs(5);
const LOG_EVERY: Duration = Duration::from_secs(20);
/// Does the work, and tells whoever sits at a terminal how far it is.
/// What stands before the first `name=` has no name of its own. `path` makes
/// paths out of what was written in some directory.
fn subject(params: &[String], path: &dyn Fn(&str) -> String) -> Result<(Option<String>, Map<String, Value>), Error> {
    let named = |a: &str| a.split_once('=').is_some_and(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'));
    let (about, rest) = match params.split_first() { Some((s, rest)) if !named(s) => (Some(path(s)), rest), _ => (None, params) };
    let mut m = pairs(rest)?;
    if let Some(Value::String(s)) = m.get_mut("path") { *s = path(s); }
    Ok((about, m))
}
fn waiting<T>(work: impl FnOnce(&Progress) -> T) -> T {
    let watch = Progress::default();
    // Whoever cannot see a line change, such as an agent, gets one now and
    // then: silence for minutes looks like a program that hangs.
    let seen = std::io::stderr().is_terminal();
    let (over, wait) = std::sync::mpsc::channel::<()>();
    std::thread::scope(|s| {
        let w = watch.clone();
        s.spawn(move || {
            let (from, mut told) = (Instant::now(), false);
            while let Err(RecvTimeoutError::Timeout) = wait.recv_timeout(match (seen, told) { (true, true) => Duration::from_millis(250), (true, false) => PATIENCE, (false, false) => LOG_AFTER, (false, true) => LOG_EVERY }) {
                let what: String = w.now().map(|n| n.to_string()).unwrap_or_default().chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
                if !seen { eprintln!("aperture: still working after {} s{}{what}", from.elapsed().as_secs(), if what.is_empty() { "" } else { ": " }); told = true; continue; }
                // One line, and it may not wrap.
                let line = format!("{} s  {what}", from.elapsed().as_secs());
                let cut: String = line.chars().take(120).collect();
                eprint!("\r\x1b[K{cut}{}  (Ctrl-C ends it)", if cut.len() < line.len() { "…" } else { "" });
                told = true;
            }
            if told && seen { eprint!("\r\x1b[K"); }
        });
        let r = work(&watch);
        drop(over);
        r
    })
}
fn run(mut cli: Cli) -> Result<u8, Error> {
    if let Cmd::Ask { query, .. } = &mut cli.cmd && query.join(" ") == "-" { *query = vec![std::io::read_to_string(std::io::stdin())?]; }
    let root = cli.root.clone().unwrap_or_else(|| aperture_lib::find_root(&std::env::current_dir().unwrap_or_default()));
    let root = root.canonicalize().map_err(|e| Error::invalid(format!("{}: {e}", root.display())))?;
    match &cli.cmd {
        Cmd::Trust { revoke } => {
            aperture_service::trust(&root, !revoke)?;
            let c = aperture_lib::read_config(&root)?;
            for x in &c.plugins { eprintln!("plugin {}: {}", x.name, x.command.join(" ")); }
            for x in &c.indexers { eprintln!("indexer {}: {}", x.name, x.command.join(" ")); }
            if !revoke { eprintln!("Servers will run installed indexers here, which may run the project's build scripts; `[precise] auto = false` in aperture.toml prevents that."); }
            println!("{}", json!({ "root": root, "trusted": !revoke }));
            return Ok(0);
        }
        Cmd::Serve => { aperture_service::serve(&root, cli.trust)?; return Ok(0); }
        Cmd::Mcp => {
            let c = if cli.ephemeral { Client::ephemeral(&root, cli.trust)? } else { Client::new(&root, true, cli.trust)? };
            aperture_mcp::run(&c, std::io::stdin().lock(), std::io::stdout())?;
            return Ok(0);
        }
        Cmd::Ask { query, .. } if query.join(" ").trim().is_empty() => {
            let config = aperture_lib::read_config(&root)?;
            if !config.plugins.is_empty() && (cli.trust || aperture_service::is_trusted(&root)) {
                let project = aperture_lib::Aperture::open(&root, aperture_lib::Options { config: Some(config), trust_project: true, ephemeral: true })?;
                let r = project.analyze("ask", &Default::default())?;
                print!("{}", r.notes.join("\n"));
            } else { print!("{}", aperture_lib::query_page(&config)); }
            return Ok(0);
        }
        _ => {}
    }
    let (op, mut args) = asked(&cli, &root)?;
    if !matches!(op, "analyze" | "read") && let Some(l) = cli.limit { args.insert("limit".into(), l.into()); }
    if let Some(c) = &cli.cursor { args.insert("cursor".into(), c.clone().into()); }
    if cli.ephemeral && matches!(cli.cmd, Cmd::Backfill { .. }) { return Err(Error::invalid("`backfill` keeps metrics of old versions for `trend`, and --ephemeral keeps nothing; run it without that").into()); }
    // To say what there is needs no index, so it makes none.
    let c = if cli.ephemeral || matches!(op, "catalogue" | "analyses") { Client::ephemeral(&root, cli.trust)? } else { Client::new(&root, false, cli.trust)?.auto_index(cli.auto_index) };
    let r: Reply = waiting(|w| c.call_with(&Request::new(op, args), w))?;
    if matches!(cli.cmd, Cmd::Index { .. }) && !cli.ephemeral {
        eprintln!("The code is indexed and can be asked about. Now its history; to stop this loses nothing, and `aperture index` goes on from there.");
        waiting(|w| c.call_with(&Request::new("read_history", Map::new()), w))?;
    }
    for w in &r.warnings { eprintln!("warning: {w}"); }
    let check = matches!(cli.cmd, Cmd::Review { check: true, .. } | Cmd::Analyze { check: true, .. });
    let code = if check && serde_json::from_value::<Report>(r.data.clone()).is_ok_and(|r| fails(&r)) { 4 } else { 0 };
    let text = shown(&cli, op, r, &c)?;
    // A closed pipe (`| head`) is not an error.
    match std::io::stdout().write_all(text.as_bytes()) { Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => Err(e.into()), _ => Ok(code) }
}
/// Warnings and errors count; notes are advice, wherever they stand.
fn fails(r: &Report) -> bool { match &r.shape { Shape::Findings { items } => items.iter().any(|i| i.severity != Severity::Note), Shape::Sections { sections } => sections.iter().any(fails), _ => false } }
/// The operation that a command stands for, and its arguments.
fn asked(cli: &Cli, root: &std::path::Path) -> Result<(&'static str, Map<String, Value>), Error> {
    let p = |t: &str| from_here(root, t);
    // Parameters of an analysis: those that were given, and the limit.
    let given = |v: Vec<(&str, Value)>| -> Value { v.into_iter().chain([("limit", json!(cli.limit))]).filter(|x| !x.1.is_null()).map(|(k, v)| (k.to_string(), v)).collect::<Map<_, _>>().into() };
    let (op, args) = match &cli.cmd {
        Cmd::Trust { .. } | Cmd::Serve | Cmd::Mcp => unreachable!("done without a request"),
        Cmd::Index { rebuild } => (if *rebuild { "rebuild" } else { "refresh" }, json!({})),
        Cmd::Status => ("status", json!({})),
        Cmd::Outline { path } => ("outline", json!({ "path": p(path) })),
        Cmd::Symbols { name, kind, path, exported } => ("symbols", json!({ "name": name, "kind": kind, "path": path, "exported": exported.then_some(true) })),
        Cmd::Symbol(t) => ("symbol", json!({ "target": p(&t.target) })),
        Cmd::Read(t) => ("read", json!({ "target": p(&t.target), "lines": cli.limit })),
        Cmd::Grep { pattern, ignore_case, literal, glob, context } => ("grep", json!({ "pattern": pattern, "ignore_case": ignore_case, "literal": literal, "glob": glob, "context": context })),
        Cmd::Search { query, kind } => ("search", json!({ "query": query, "kinds": kind })),
        Cmd::Similar { snippet, language, target, threshold, path } => {
            let s = if snippet.as_deref() == Some("-") { Some(std::io::read_to_string(std::io::stdin())?) } else { snippet.clone() };
            ("analyze", json!({ "analysis": "similar", "params": given(vec![("snippet", json!(s)), ("language", json!(language)), ("target", json!(target)), ("threshold", json!(threshold)), ("path", json!(path))]) }))
        }
        Cmd::Pattern { pattern, language, path, inside, not_inside, has, not_has } => {
            ("analyze", json!({ "analysis": "pattern", "params": given(vec![("pattern", json!(pattern)), ("language", json!(language)), ("path", json!(path)), ("inside", json!(inside)), ("not_inside", json!(not_inside)), ("has", json!(has)), ("not_has", json!(not_has))]) }))
        }
        Cmd::Review { from, to, only, .. } => {
            ("analyze", json!({ "analysis": "review", "params": given(vec![("from", json!(from)), ("to", json!(to)), ("only", json!(only))]) }))
        }
        Cmd::Map { focus, budget, path } => ("analyze", json!({ "analysis": "map", "params": { "focus": focus.iter().map(|f| p(f)).collect::<Vec<_>>().join(","), "budget": budget, "path": path.clone().unwrap_or_default() } })),
        Cmd::Goto { at } => ("goto", json!({ "at": p(at) })),
        Cmd::Refs { target, policy, kind } => ("refs", json!({ "target": p(target), "policy": policy, "kinds": kind.iter().map(|k| k.to_uppercase().replace('-', "_")).collect::<Vec<_>>() })),
        Cmd::Callers { target, depth } => ("calls", json!({ "target": p(target), "depth": depth, "direction": "in" })),
        Cmd::Callees { target, depth } => ("calls", json!({ "target": p(target), "depth": depth, "direction": "out" })),
        Cmd::Deps { target, on, reverse, depth, mechanism, tests } => ("deps", json!({ "target": p(target), "on": on.as_ref().map(|t| p(t)), "tests": tests, "direction": if *reverse { "in" } else { "out" }, "depth": depth, "mechanism": mechanism })),
        Cmd::Comments { target, marker } => ("comments", json!({ "target": p(target), "marker": marker })),
        Cmd::Annotate { target, kind, body, data, author } => ("annotate", json!({ "target": p(target), "kind": kind, "body": body, "author": author.clone().or_else(|| std::env::var("USER").ok()), "data": data.as_ref().map(|d| serde_json::from_str::<Value>(d).map_err(|e| Error::invalid(format!("--data: {e}")))).transpose()? })),
        Cmd::Annotations { remove: Some(id), .. } => ("annotation_remove", json!({ "id": id })),
        Cmd::Annotations { confirm: Some(id), .. } => ("annotation_confirm", json!({ "id": id })),
        Cmd::Annotations { plan: Some(k), .. } => ("annotation_plan", json!({ "kind": k })),
        Cmd::Annotations { target, kind, status, .. } => ("annotations", json!({ "target": target.as_ref().map(|t| p(t)), "kind": kind, "status": status })),
        Cmd::History(t) => ("history", json!({ "target": p(&t.target) })),
        Cmd::Log { path } => ("log", json!({ "path": p(path) })),
        Cmd::Blame(t) => ("blame", json!({ "target": p(&t.target) })),
        Cmd::Diff { from, to, only, kind, path } => ("diff", json!({ "from": from, "to": to, "only": only.clone().unwrap_or_default(), "kind": kind, "path": path.clone().unwrap_or_default() })),
        Cmd::Backfill { commits } => ("backfill", json!({ "commits": commits })),
        Cmd::Limits => ("limits", json!({})),
        Cmd::Analyze { analysis: None, .. } if !cli.bare && matches!(cli.format.as_deref(), None | Some("text" | "compact")) => ("catalogue", json!({})),
        Cmd::Analyze { analysis: None, .. } => ("analyses", json!({})),
        Cmd::Analyze { analysis, help: true, .. } => ("catalogue", json!({ "name": analysis })),
        Cmd::Analyze { analysis: Some(a), params, .. } if a.contains(' ') && params.is_empty() => ("catalogue", json!({ "name": a })),
        Cmd::Analyze { analysis, params, .. } => {
            let (about, mut m) = subject(params, &p)?;
            if let Some(l) = cli.limit { m.insert("limit".into(), l.into()); }
            ("analyze", json!({ "analysis": analysis, "subject": about, "params": m }))
        }
        Cmd::Ask { query, explain } => {
            let mut m = json!({ "query": query.join(" "), "explain": explain }).as_object().unwrap().clone();
            if let Some(l) = cli.limit { m.insert("limit".into(), l.into()); }
            ("analyze", json!({ "analysis": "ask", "params": m }))
        }
        Cmd::Import { file, view, prefix } => ("import_view", json!({ "view": view, "prefix": prefix, "file": std::path::absolute(file)? })),
        Cmd::Precise => ("precise", json!({})),
        Cmd::Query { query } => ("query", json!({ "query": query })),
        Cmd::Lang { language: Some(l), command: Some(c), params } => { let (about, m) = subject(params, &p)?; ("extension", json!({ "language": l, "command": c, "subject": about, "params": m })) }
        Cmd::Lang { .. } => ("extensions", json!({})),
    };
    let Value::Object(args) = args else { unreachable!("arguments are an object") };
    Ok((op, args))
}
/// The answer in the format that was asked for.
fn shown(cli: &Cli, op: &str, r: Reply, c: &Client) -> Result<String, Error> {
    Ok(match cli.format.as_deref().unwrap_or(if matches!(cli.cmd, Cmd::Ask { .. }) { "compact" } else { "json" }) {
        _ if op == "catalogue" => {
            let t = r.data.as_str().unwrap_or("").to_string();
            if matches!(cli.cmd, Cmd::Analyze { analysis: None, .. }) { t + "Run one with `aperture analyze NAME [SUBJECT] [name=value …]`; `aperture analyze NAME --help` says what it takes.\n" } else { t }
        }
        "json" => serde_json::to_string_pretty(&if cli.bare { r.data } else { serde_json::to_value(&r).unwrap_or_default() }).unwrap_or_default() + "\n",
        "text" if op == "read" => r.data["text"].as_str().unwrap_or("").to_string() + "\n",
        f => {
            let title = match &cli.cmd { Cmd::Analyze { analysis: Some(a), .. } => a.clone(), Cmd::Ask { .. } => "Answer".into(), _ => op.replace('_', " ") };
            let mut rep = to_report(&title, &r.data);
            if r.truncated { rep.omitted = (r.total.unwrap_or(0) as u64).saturating_sub(cli.limit.unwrap_or(100)).max(1); }
            c.call(&Request::new("render", json!({ "report": rep, "format": f }).as_object().unwrap().clone()))?.data.as_str().unwrap_or("").to_string()
        }
    })
}
/// What to do for whoever types only the name: questions, not 36 commands.
const START: &str = "\
What did my change do, what may it break?    aperture review [REVISION]
What is wrong, risky, copied, unused, …?     aperture analyze          lists over 60 ready-made answers
                                             aperture analyze \"words\"  finds the one you need
How is one thing tied to others?             aperture deps A [B]   aperture callers NAME   aperture refs NAME
Which code has these properties?             aperture ask 'find functions f where f.parameters > 5'
How does A get to B?                         aperture ask          explains the query language
Which code looks like this?                  aperture pattern '$X.unwrap()'
Where is it, and what is it?                 aperture search WORDS   aperture map   aperture symbol NAME
";
/// Other words that people look for a command by, as analyses have them.
const WORDS: &[(&str, &str)] = &[
    ("outline", "overview of a file,contents,structure of a file,skeleton"), ("symbol", "defined,definition,declaration,signature"), ("symbols", "defined,list functions,list classes"),
    ("goto", "definition,jump"), ("refs", "references,usages,used,mentions"), ("callers", "calls,who calls,invoked"), ("callees", "calls,called by it,invokes"),
    ("deps", "dependencies,imports,imported,pulls in,between directories"), ("history", "evolution,change by change,over time,versions"), ("log", "commits"), ("blame", "author,last touched,who wrote"),
    ("diff", "moved,renamed,compare,since"), ("review", "pull request,merge,summary"), ("map", "overview,introduction,important"), ("pattern", "every place,every spot,structural search,code shape"),
    ("grep", "regex,text"), ("search", "words,mention,topic"), ("ask", "filter,longer than,more than,chain of calls,path from,query"), ("status", "size,languages,indexed"), ("read", "source,body"),
];
/// A command that does not exist, or a question typed as one, is a search among
/// the commands and the analyses.
fn unknown_command() -> String {
    use aperture_lib::module_api::{Manifest, catalogue};
    let (mut said, mut root, mut args) = (vec![], None, std::env::args().skip(1));
    while let Some(a) = args.next() {
        match a.as_str() {
            "-C" | "--root" => root = args.next().map(PathBuf::from),
            "-f" | "--format" | "-n" | "--limit" | "--cursor" => { args.next(); }
            _ if a.starts_with('-') => {}
            _ => said.push(a),
        }
    }
    let said = said.join(" ");
    let mut all: Vec<Manifest> = Cli::command().get_subcommands().map(|c| Manifest { group: catalogue::COMMAND.into(), ..Manifest::new(c.get_name(), &c.get_about().map(|a| a.to_string()).unwrap_or_default()).words(WORDS.iter().find(|w| w.0 == c.get_name()).map_or("", |w| w.1)) }).collect();
    let commands: Vec<String> = all.iter().map(|m| m.id.clone()).collect();
    // Without a project there are still the commands.
    let analyses = root.or_else(|| Some(aperture_lib::find_root(&std::env::current_dir().ok()?))).and_then(|d| Client::new(&d.canonicalize().ok()?, false, false).ok()).and_then(|c| c.call(&Request::new("analyses", Map::new())).ok());
    // Some analyses are commands as well, and those are shorter.
    all.extend(analyses.and_then(|r| serde_json::from_value::<Vec<Manifest>>(r.data).ok()).unwrap_or_default().into_iter().filter(|m| !commands.contains(&m.id)));
    let near = catalogue::commands(&all, &said).map_or(String::new(), |t| format!(" Near it:\n{t}"));
    format!("`{said}` is not a command.{near}\n`aperture --help` lists the commands, `aperture analyze` the ready-made answers.")
}
fn main() -> std::process::ExitCode {
    if std::env::args_os().len() == 1 { print!("{START}\nEvery command: aperture --help\n"); return 0.into(); }
    #[cfg(feature = "tracy")]
    {
        use tracing_subscriber::layer::SubscriberExt;
        let _ = tracing_subscriber::util::SubscriberInitExt::try_init(tracing_subscriber::registry().with(tracing_tracy::TracyLayer::default()));
    }
    let cli = Cli::try_parse().unwrap_or_else(|e| {
        if e.kind() != clap::error::ErrorKind::InvalidSubcommand { e.exit() }
        eprintln!("error: {}", unknown_command());
        std::process::exit(2)
    });
    match run(cli) {
        Ok(c) => c.into(),
        Err(e) => { eprintln!("error: {e}"); match e { Error::NotFound(_) => 3, Error::Invalid(_) => 2, _ => 1 }.into() }
    }
}
