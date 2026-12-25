//! Random questions about real code, to check by hand: `sample <folder>
//! <seed> <count>`. Each shows a function, a question and the answer.
use aperture_analysis_flow::*;
use aperture_model::Span;
use aperture_module_api::LanguageModule;
use aperture_testkit::Rng;
use std::path::{Path, PathBuf};

static ALL: [&(dyn LanguageModule + Sync); 4] = [&aperture_lang_typescript::TypeScript, &aperture_lang_rust::Rust, &aperture_lang_python::Python, &aperture_lang_go::Go];

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (p, name) = (e.path(), e.file_name());
        if e.file_type().is_ok_and(|t| t.is_dir()) { if !["node_modules", "target", ".git", "dist"].iter().any(|x| name == *x) { files(&p, out); } } else if ALL.iter().any(|m| m.matches(&p.to_string_lossy())) { out.push(p); }
    }
}
fn main() {
    let arg = |i: usize| std::env::args().nth(i);
    let dir = PathBuf::from(arg(1).expect("a folder"));
    let mut r = Rng(arg(2).and_then(|s| s.parse().ok()).unwrap_or(1));
    let mut left: usize = arg(3).and_then(|s| s.parse().ok()).unwrap_or(5);
    let mut list = vec![];
    files(&dir, &mut list);
    list.sort();
    while left > 0 {
        let p = &list[r.below(list.len())];
        let path = p.to_string_lossy().to_string();
        let (Ok(src), Some(m)) = (std::fs::read_to_string(p), ALL.iter().find(|m| m.matches(&path))) else { continue };
        let Some(f) = analyze_file(*m, &path, &src) else { continue };
        let g = &f.functions[r.below(f.functions.len())];
        let text = g.span.text(&src);
        if g.parent == u32::MAX || !(6..30).contains(&text.lines().count()) { continue; }
        let calls: Vec<Span> = g.nodes.clone().map(|n| &f.nodes[n as usize]).filter(|n| n.kind == NodeKind::Call).map(|n| n.span).collect();
        let places: Vec<Span> = f.places().filter(|(_, p)| g.nodes.contains(&p.node)).map(|(_, p)| p.span).collect();
        if calls.len() < 3 || places.is_empty() { continue; }
        let line = |at: u32| src[..at as usize].matches('\n').count() as i32;
        let say = |s: Span| format!("{}:`{}`", line(s.start) + 1 - line(g.span.start), s.text(&src).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(70).collect::<String>());
        println!("\n=== {path}");
        for (i, l) in text.lines().enumerate() { println!("{:3} {l}", i + 1); }
        let mut pick = |v: &[Span]| v[r.below(v.len())];
        let (mut a, mut b, mut c) = (pick(&calls), pick(&calls), pick(&calls));
        for _ in 0..30 { if a.end <= b.start && c != a && c != b { break; } (a, b, c) = (pick(&calls), pick(&calls), pick(&calls)); }
        println!("ORDER {} then {} avoiding {}\n   {:?}", say(a), say(b), say(c), f.path(At::Code(a), At::Code(b), &[c]).map(|r| (r.certain, r.nodes.iter().map(|n| say(f.nodes[*n as usize].span)).collect::<Vec<_>>())));
        // Mostly questions with a yes: those say more.
        let (mut a, mut b) = (pick(&places), pick(&places));
        for _ in 0..12 { if a.end <= b.start && f.value_path(a, b, &[]).is_some() { break; } (a, b) = (pick(&places), pick(&places)); }
        println!("VALUE {} to {}\n   {:?}", say(a), say(b), f.value_path(a, b, &[]).map(|r| (r.certain, r.inside, r.steps.iter().map(|s| format!("{:?} {}", s.how, say(f.place(s.place).span))).collect::<Vec<_>>())));
        left -= 1;
    }
}
