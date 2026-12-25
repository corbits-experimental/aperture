//! Resolves names with stack graphs and prints the result as JSON for
//! `aperture import --view stack-graphs`.
//!
//! aperture-stack-graphs ROOT > names.json

use ignore::WalkBuilder;
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use stack_graphs::arena::Handle;
use stack_graphs::graph::{Node, StackGraph};
use stack_graphs::partial::{PartialPath, PartialPaths};
use stack_graphs::stitching::{Database, DatabaseCandidates, ForwardPartialPathStitcher, StitcherConfig};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::time::{Duration, Instant};
use tree_sitter_stack_graphs::loader::LanguageConfiguration;
use tree_sitter_stack_graphs::{CancelAfterDuration, NoCancellation, Variables, FILE_PATH_VAR, ROOT_PATH_VAR};

/// Some files make the rules explode; give up on them, not on the project.
const PER_FILE: Duration = Duration::from_secs(5);

fn main() {
    std::panic::set_hook(Box::new(|_| {}));
    let root = std::env::args().nth(1).unwrap_or_else(|| { eprintln!("usage: aperture-stack-graphs ROOT"); std::process::exit(2) });
    let mut by_ext: BTreeMap<&str, Vec<(String, String)>> = BTreeMap::new();
    let group = |e: &str| Some(match e { "ts" | "mts" | "cts" => "ts", "tsx" => "tsx", "js" | "jsx" | "mjs" | "cjs" => "js", "py" | "pyi" => "py", "java" => "java", _ => return None });
    for f in WalkBuilder::new(&root).require_git(false).build().flatten() {
        let Some(g) = f.path().extension().and_then(|e| e.to_str()).and_then(group) else { continue };
        if f.metadata().map_or(true, |m| !m.is_file() || m.len() > 1 << 20) { continue; }
        let (Ok(p), Ok(s)) = (f.path().strip_prefix(&root), std::fs::read_to_string(f.path())) else { continue };
        by_ext.entry(g).or_default().push((p.to_string_lossy().into_owned(), s));
    }
    // TypeScript and TSX files import each other but have separate rules, so
    // each kind is resolved within itself.
    let docs: Vec<Value> = std::thread::scope(|s| {
        let hs: Vec<_> = by_ext.into_iter().map(|(g, files)| s.spawn(move || resolve(g, files))).collect();
        hs.into_iter().flat_map(|h| h.join().unwrap_or_else(|_| { eprintln!("a language could not be resolved"); vec![] })).collect()
    });
    println!("{}", json!({ "tool": "stack-graphs 0.14", "documents": docs }));
}
/// The library panics on some code; that costs one file, not the project.
fn quietly<T>(f: impl FnOnce() -> T) -> Option<T> { std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok() }
fn rules(g: &str) -> LanguageConfiguration {
    match g {
        "ts" => tree_sitter_stack_graphs_typescript::language_configuration_typescript(&NoCancellation),
        "tsx" => tree_sitter_stack_graphs_typescript::language_configuration_tsx(&NoCancellation),
        "js" => tree_sitter_stack_graphs_javascript::language_configuration(&NoCancellation),
        "py" => tree_sitter_stack_graphs_python::language_configuration(&NoCancellation),
        _ => tree_sitter_stack_graphs_java::language_configuration(&NoCancellation),
    }
}
fn resolve(g: &str, files: Vec<(String, String)>) -> Vec<Value> {
    let t0 = Instant::now();
    let cfg = rules(g);
    let mut graph = StackGraph::new();
    let mut partials = PartialPaths::new();
    let mut db = Database::new();
    let _ = graph.add_from_graph(&cfg.builtins);
    let config = StitcherConfig::default().with_detect_similar_paths(!cfg.no_similar_paths_in_file);
    let builtin: Vec<_> = graph.iter_files().collect();
    for f in builtin { let _ = ForwardPartialPathStitcher::find_minimal_partial_path_set_in_file(&graph, &mut partials, f, config, &stack_graphs::NoCancellation, |g, ps, p| { db.add_partial_path(g, ps, p.clone()); }); }
    let mut ok = Vec::new();
    let mut failed = 0;
    for (path, src) in &files {
        let Ok(file) = graph.add_file(path) else { continue };
        let mut vars = Variables::new();
        let _ = vars.add(FILE_PATH_VAR.into(), path.as_str().into());
        let _ = vars.add(ROOT_PATH_VAR.into(), "".into());
        let _ = vars.add("PROJECT_NAME".into(), "".into());
        let limit = CancelAfterDuration::new(PER_FILE);
        let built = quietly(|| cfg.sgl.build_stack_graph_into(&mut graph, file, src, &vars, &limit).map_err(|e| e.to_string()).and_then(|_| {
            ForwardPartialPathStitcher::find_minimal_partial_path_set_in_file(&graph, &mut partials, file, config, &(&limit as &dyn tree_sitter_stack_graphs::CancellationFlag), |g, ps, p| { db.add_partial_path(g, ps, p.clone()); }).map_err(|e| e.to_string())
        })).unwrap_or(Err("stack-graphs crashed".into()));
        match built { Ok(_) => ok.push((file, path, src)), Err(e) => { failed += 1; if failed <= 3 { eprintln!("{path}: {}", e.lines().next().unwrap_or("")); } } }
    }
    let t1 = t0.elapsed();
    // Byte range of a node's name in its file.
    let span = |graph: &StackGraph, n: Handle<Node>| -> Option<(String, usize, usize)> {
        let s = &graph.source_info(n)?.span;
        let (a, b) = (s.start.containing_line.start + s.start.column.utf8_offset, s.end.containing_line.start + s.end.column.utf8_offset);
        let f = graph[n].file()?;
        (b > a).then(|| (graph[f].name().to_string(), a, b))
    };
    type Place = (String, usize, usize);
    let (mut refs, mut hit) = (0usize, 0usize);
    let mut leads: BTreeMap<Place, BTreeSet<Place>> = BTreeMap::new();
    for (file, path, _) in &ok {
        let starts: Vec<_> = graph.nodes_for_file(*file).filter(|n| graph[*n].is_reference()).collect();
        refs += starts.len();
        let mut found: HashMap<Handle<Node>, Vec<PartialPath>> = HashMap::new();
        let limit = CancelAfterDuration::new(PER_FILE);
        let done = quietly(|| ForwardPartialPathStitcher::find_all_complete_partial_paths(&mut DatabaseCandidates::new(&graph, &mut partials, &mut db), starts, config, &(&limit as &dyn tree_sitter_stack_graphs::CancellationFlag), |_, _, p| found.entry(p.start_node).or_default().push(p.clone())));
        // What was found before a crash or timeout may miss a shadowing name.
        if !matches!(done, Some(Ok(_))) { failed += 1; continue; }
        for (r, paths) in found {
            let Some(at) = span(&graph, r) else { continue };
            // An inner binding hides outer ones.
            let seen: Vec<_> = paths.iter().enumerate().filter(|(i, p)| !paths.iter().enumerate().any(|(j, q)| *i != j && q.shadows(&mut partials, p))).filter_map(|(_, p)| span(&graph, p.end_node)).filter(|d| (&d.0, d.1) != (*path, at.1)).collect();
            leads.entry(at).or_default().extend(seen);
        }
    }
    let mut occ: HashMap<String, BTreeSet<(usize, usize, bool, String)>> = HashMap::new();
    for (at, defs) in &leads {
        // A local name leads nowhere else, unless it is an import, which is
        // itself a reference to the original.
        let here: Vec<&Place> = defs.iter().filter(|d| d.0 == at.0).collect();
        let mut to: BTreeSet<&Place> = if here.is_empty() { defs.iter().collect() } else {
            here.into_iter().flat_map(|d| match leads.get(d) { Some(o) if o.iter().any(|x| x.0 != d.0) => o.iter().filter(|x| x.0 != d.0).collect(), _ => vec![d] }).collect()
        };
        to.remove(at);
        if to.is_empty() || to.len() > 4 { continue; }
        hit += 1;
        for (f, x, y) in to {
            let id = format!("{f}:{x}");
            occ.entry(f.clone()).or_default().insert((*x, *y, true, id.clone()));
            occ.entry(at.0.clone()).or_default().insert((at.1, at.2, false, id));
        }
    }
    eprintln!("{g}: {} files in {:.1}s + {:.1}s, {failed} gave up, {hit} of {refs} references resolved", files.len(), t1.as_secs_f32(), (t0.elapsed() - t1).as_secs_f32());
    ok.iter().filter_map(|(_, path, src)| {
        let v = occ.remove(path.as_str())?;
        let mut h = Sha1::new();
        h.update(format!("blob {}\0", src.len()));
        h.update(src);
        let blob: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
        Some(json!({ "path": Path::new(path), "blob": blob, "names": v }))
    }).collect()
}
