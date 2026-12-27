//! Every use that the index links to a definition, one per line, to compare
//! with what a compiler says (`evals/references`): file, line, column, kind,
//! confidence, and the file and line of the definition. With `dispatch` after
//! the project: every method, and each that can run in its place.
use aperture_lib::{Aperture, model::*};

fn main() {
    let root = std::path::PathBuf::from(std::env::args().nth(1).expect("a project"));
    let ap = Aperture::with(&root, Default::default(), aperture_lib::modules(), aperture_lib::memory_stores(&root)).unwrap();
    ap.refresh().unwrap();
    let g = ap.code_graph().unwrap();
    // Where the name is, not its decorators.
    let mut lines: std::collections::HashMap<String, String> = Default::default();
    let mut line_of = |n: &Node<'_>| { let s = lines.entry(n.path().to_string()).or_insert_with(|| std::fs::read_to_string(root.join(n.path())).unwrap_or_default()); if n.kind == NodeKind::Symbol { s[..n.name_start() as usize].matches('\n').count() + 1 } else { 1 } };
    let mut out = std::collections::BTreeSet::new();
    if std::env::args().nth(2).as_deref() == Some("dispatch") {
        let v = Dispatch::new(&g, &|l| ap.modules().semantics(l));
        for m in v.tops() { for o in v.below(m) { let (a, b) = (g.at(m), g.at(o)); out.insert(format!("{}\t{}\t{}\t{}", a.path(), line_of(&a), b.path(), line_of(&b))); } }
        for (_, n) in g.symbols().filter(|(_, n)| SymbolKind::parse(n.sub()).is_some_and(|k| k.is_callable())) { out.insert(format!("@{}\t{}", n.path(), line_of(&n))); }
        for l in out { println!("{l}"); }
        return;
    }
    let mut src: std::collections::HashMap<&str, String> = Default::default();
    for e in g.edges().filter(|e| e.best() && e.kind.is_use()) {
        let to = &g.at(e.to);
        let s = src.entry(e.path()).or_insert_with(|| std::fs::read_to_string(root.join(e.path())).unwrap_or_default());
        let start = e.start as usize;
        let line = s[..start].rfind('\n').map_or(0, |i| i + 1);
        out.insert(format!("{}\t{}\t{}\t{}\t{}\t{}\t{}", e.path(), e.line, start - line, e.kind.as_str(), format!("{:?}", e.confidence()).to_lowercase(), to.path(), line_of(to)));
    }
    for l in out { println!("{l}"); }
}
