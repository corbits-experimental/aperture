//! Read every file of a project: `project <folder>`. Prints times, how much is
//! certain and what could not be followed.
use aperture_analysis_flow::*;
use aperture_module_api::LanguageModule;
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

static ALL: [&(dyn LanguageModule + Sync); 4] = [&aperture_lang_typescript::TypeScript, &aperture_lang_rust::Rust, &aperture_lang_python::Python, &aperture_lang_go::Go];

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (p, name) = (e.path(), e.file_name());
        if e.file_type().is_ok_and(|t| t.is_dir()) { if !["node_modules", "target", ".git", "dist"].iter().any(|x| name == *x) { files(&p, out); } } else if ALL.iter().any(|m| m.matches(&p.to_string_lossy())) { out.push(p); }
    }
}
#[derive(Default)]
struct Sum { files: usize, bytes: usize, parse: f64, flow: f64, slowest: (f64, String), functions: usize, unclear: usize, nodes: usize, next: (usize, usize), places: usize, flows: (usize, usize), why: BTreeMap<String, usize> }
fn main() {
    let dir = PathBuf::from(std::env::args().nth(1).expect("a folder"));
    let show = std::env::args().nth(2);
    let mut list = vec![];
    files(&dir, &mut list);
    let start = Instant::now();
    let one = |p: &PathBuf| {
        let path = p.strip_prefix(&dir).unwrap().to_string_lossy().to_string();
        let src = std::fs::read_to_string(p).ok()?;
        let m = *ALL.iter().find(|m| m.matches(&path))?;
        let t = Instant::now();
        m.parse(&path, &src)?;
        let parse = t.elapsed().as_secs_f64();
        let t = Instant::now();
        let f = analyze_file(m, &path, &src)?;
        // It parses as well.
        let flow = t.elapsed().as_secs_f64() - parse;
        let mut s = Sum { files: 1, bytes: src.len(), parse, flow, slowest: (flow, path.clone()), functions: f.functions.len() - 1, nodes: f.nodes.len(), places: f.places().count(), ..Default::default() };
        let mut unclear: Vec<u32> = f.gaps.iter().map(|g| g.function).filter(|f| *f != 0).collect();
        unclear.sort_unstable();
        unclear.dedup();
        s.unclear = unclear.len();
        for g in &f.gaps {
            *s.why.entry(format!("{:?}", g.why)).or_default() += 1;
            if show.as_deref() == Some(&format!("{:?}", g.why)) { println!("{path}:{} {}", src[..g.span.start as usize].lines().count(), g.span.text(&src).chars().take(100).collect::<String>().replace('\n', " ")); }
        }
        s.next = (f.next.iter().filter(|e| e.certain).count(), f.next.len());
        s.flows = f.links();
        Some((p.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default(), s))
    };
    let all: Vec<(String, Sum)> = list.par_iter().filter_map(one).collect();
    let wall = start.elapsed().as_secs_f64();
    let mut by: BTreeMap<String, Sum> = BTreeMap::new();
    for (e, s) in all {
        for key in [e, "all".into()] {
            let t = by.entry(key).or_default();
            t.files += s.files; t.bytes += s.bytes; t.parse += s.parse; t.flow += s.flow; t.functions += s.functions; t.unclear += s.unclear; t.nodes += s.nodes; t.places += s.places;
            t.next.0 += s.next.0; t.next.1 += s.next.1; t.flows.0 += s.flows.0; t.flows.1 += s.flows.1;
            if s.slowest.0 > t.slowest.0 { t.slowest = s.slowest.clone(); }
            for (k, n) in &s.why { *t.why.entry(k.clone()).or_default() += n; }
        }
    }
    println!("{:.2} s on all cores", wall);
    for (k, s) in by {
        println!("{k}: {} files, {:.1} MB, {} functions, {} with a gap; one core: parse {:.2} s, flow {:.2} s, slowest {:.3} s {}", s.files, s.bytes as f64 / 1e6, s.functions, s.unclear, s.parse, s.flow, s.slowest.0, s.slowest.1);
        println!("  {} nodes, {} of {} steps certain; {} places, {} of {} value links certain; gaps {:?}", s.nodes, s.next.0, s.next.1, s.places, s.flows.0, s.flows.1, s.why);
    }
}
