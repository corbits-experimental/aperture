//! What Aperture says about the cases, in the form that the oracles use.
//!
//! A fact is a line of `expected/<language>.tsv`: case, facet, place, name and
//! answers. The facets are
//! - `def`: the kind of what is defined at a place;
//! - `export`: whether other files can use it;
//! - `import`: the files that an import leads to;
//! - `use`, `call`: the definitions that a name leads to (`call`: by a call);
//! - `runs`: what else can run where a method is called.
use aperture_lib::{Aperture, model::*};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said { pub answers: BTreeSet<String>, pub certain: bool, pub call: bool }
/// (facet, place) and what was said there. `use` and `call` are both `use`.
pub type Facts = BTreeMap<(String, String), Said>;

pub fn family(kind: &str) -> &str {
    match kind {
        "method" | "constructor" => "function", "constant" => "variable", "property" => "field",
        "struct" | "union" => "class", "trait" => "interface", k => k,
    }
}

pub fn of(root: &Path, history: bool) -> Facts {
    let ap = Aperture::with(root, Default::default(), aperture_lib::modules(), aperture_lib::memory_stores(root)).unwrap();
    ap.refresh().unwrap();
    let g = ap.code_graph().unwrap();
    let mut texts: HashMap<String, String> = HashMap::new();
    let mut text = |p: &str| texts.entry(p.into()).or_insert_with(|| std::fs::read_to_string(root.join(p)).unwrap_or_default()).clone();
    let mut line = |n: &Node<'_>| if n.kind == NodeKind::Symbol { text(n.path())[..n.name_start() as usize].matches('\n').count() + 1 } else { 1 };
    let mut out = Facts::new();
    if history { crate::history::add(&ap, &g, &mut out); return out; }
    for (_, n) in g.symbols() {
        if n.sub() == "impl" { continue }
        let at = format!("{}:{}:{}", n.path(), line(&n), n.name());
        out.entry(("def".into(), at.clone())).or_insert(Said { certain: true, ..Default::default() }).answers.insert(family(n.sub()).into());
        out.entry(("export".into(), at)).or_insert(Said { certain: true, ..Default::default() }).answers.insert(if n.exported { "yes" } else { "no" }.into());
    }
    for e in g.edges() {
        let to = g.at(e.to);
        if e.kind == EdgeKind::Imports {
            let s = out.entry(("import".into(), format!("{}:{}", e.path(), e.line))).or_default();
            s.certain |= e.confidence() > Confidence::Heuristic;
            // Go imports a folder, whatever its files are.
            if to.kind != NodeKind::Package { s.answers.insert(if e.path().ends_with(".go") { to.path().rsplit_once('/').map_or(String::new(), |d| format!("{}/", d.0)) } else { to.path().into() }); }
        } else if e.kind.is_use() && to.kind != NodeKind::Package {
            let t = std::fs::read_to_string(root.join(e.path())).unwrap_or_default();
            let start = e.start as usize;
            let begin = t[..start].rfind('\n').map_or(0, |i| i + 1);
            let s = out.entry(("use".into(), format!("{}:{}:{}", e.path(), e.line, start - begin))).or_default();
            // Nothing runs a file; it is not what stands on its first line.
            let file = e.kind == EdgeKind::Calls && to.kind == NodeKind::File;
            s.answers.insert(if file { format!("{}:file", to.path()) } else { format!("{}:{}", to.path(), line(&to)) });
            s.certain |= e.confidence() > Confidence::Heuristic;
            s.call |= e.kind == EdgeKind::Calls;
        }
    }
    let d = Dispatch::new(&g);
    for m in d.tops() {
        for o in d.below(m) {
            let (a, b) = (g.at(m), g.at(o));
            // Cases that happen to fit each other say nothing.
            if a.path().split('/').next() != b.path().split('/').next() { continue }
            out.entry(("runs".into(), format!("{}:{}", a.path(), line(&a)))).or_insert(Said { certain: true, ..Default::default() }).answers.insert(format!("{}:{}", b.path(), line(&b)));
        }
    }
    out
}
