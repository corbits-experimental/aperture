//! What Aperture says about the cases, in the form that the oracles use.
//!
//! A fact is a line of `expected/<language>.tsv`: case, facet, place, name and
//! answers. The facets are
//! - `def`: the kind of what is defined at a place;
//! - `export`: whether other files can use it;
//! - `import`: the files that an import leads to;
//! - `use`, `call`: the definitions that a name leads to (`call`: by a call);
//! - `runs`: what else can run where a method is called;
//! - `caller`: the function that a call stands in, or `top`;
//! - `unused`: whether nothing uses a definition, by the analysis `unused`;
//! - `public`: whether its package offers a definition to other projects;
//! - `test`: whether a file is one of tests;
//! - `flow`: whether what `source()` gives reaches a call of `sink`;
//! - `declares`: the rules of a style sheet that set a property, by what the
//!   declaration is in, and `shaped`, by a pattern with other declarations;
//! - `cycle`: the files that a file depends on in a circle, by `cycles`.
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

pub fn open(root: &Path) -> Aperture {
    let ap = Aperture::with(root, Default::default(), aperture_lib::modules(), aperture_lib::memory_stores(root)).unwrap();
    ap.refresh().unwrap();
    ap
}
pub fn of(root: &Path) -> Facts {
    let ap = open(root);
    let g = ap.code_graph().unwrap();
    let mut texts: HashMap<String, String> = HashMap::new();
    let mut text = |p: &str| texts.entry(p.into()).or_insert_with(|| std::fs::read_to_string(root.join(p)).unwrap_or_default()).clone();
    let mut line = |n: &Node<'_>| if n.kind == NodeKind::Symbol { text(n.path())[..n.name_start() as usize].matches('\n').count() + 1 } else { 1 };
    let mut out = Facts::new();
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
            if e.kind == EdgeKind::Calls {
                // Who calls: the function around it.
                let mut at = Some(e.from);
                while let Some(i) = at && !SymbolKind::parse(g.at(i).sub()).is_some_and(|k| k.is_callable()) { at = g.inc(i).find(|(e, _)| e.kind == EdgeKind::Contains).map(|x| x.1); }
                let by = at.map_or("top".into(), |i| { let n = g.at(i); format!("{}:{}", n.path(), line(&n)) });
                out.entry(("caller".into(), format!("{}:{}:{}", e.path(), e.line, start - begin))).or_insert(Said { certain: true, ..Default::default() }).answers.insert(by);
            }
        }
    }
    let run = |id: &str, p: serde_json::Value| match ap.analyze(id, p.as_object().unwrap()).unwrap().shape { Shape::Findings { items } => items, _ => vec![] };
    let unused: BTreeMap<NodeId, bool> = run("unused", serde_json::json!({ "exported": true, "unsure": true, "limit": 100_000 })).into_iter().filter_map(|f| Some((f.at.id?, f.guessed))).collect();
    for (_, n) in g.symbols() {
        let guess = unused.get(&n.id);
        out.entry(("unused".into(), format!("{}:{}:{}", n.path(), line(&n), n.name()))).or_insert(Said { certain: guess != Some(&true), ..Default::default() }).answers.insert(if guess.is_some() { "yes" } else { "no" }.into());
    }
    let shown = ap.analyze("ask", serde_json::json!({ "query": "find symbols s where s.public show s.file, s.qname, s.line", "limit": 1_000_000 }).as_object().unwrap());
    let Shape::Table { rows, .. } = shown.unwrap().shape else { panic!("no table") };
    // A fourth column says that a row is not certain.
    let shown: BTreeMap<String, bool> = rows.iter().map(|r| (r.iter().take(3).map(|c| c.as_str().map_or(c.to_string(), String::from)).collect::<Vec<_>>().join(" "), r.get(3).is_none_or(|c| c == "yes"))).collect();
    for (_, n) in g.symbols() { let known = shown.get(&format!("{} {} {}", n.path(), n.qname(), n.line)); out.entry(("public".into(), format!("{}:{}:{}", n.path(), line(&n), n.name()))).or_insert(Said { certain: known != Some(&false), ..Default::default() }).answers.insert(if known.is_some() { "yes" } else { "no" }.into()); }
    let files = ap.analyze("ask", serde_json::json!({ "query": "find files f where f.is_test", "limit": 1_000_000 }).as_object().unwrap()).unwrap();
    let Shape::Table { rows, .. } = files.shape else { panic!("no table") };
    let tests: BTreeSet<&str> = rows.iter().filter_map(|r| r[0].as_str()).collect();
    for (_, n) in g.nodes().filter(|(_, n)| n.kind == NodeKind::File) { out.insert(("test".into(), n.path().into()), Said { answers: [if tests.contains(n.path()) { "yes" } else { "no" }.to_string()].into(), certain: true, call: false }); }
    // The dependencies that hold each circle together name all of a small one.
    let circles = ap.analyze("cycles", serde_json::json!({ "tests": true, "view": "cuts", "limit": 1_000_000 }).as_object().unwrap()).unwrap();
    let Shape::Sections { sections } = circles.shape else { panic!("no sections") };
    for c in sections {
        let Shape::Table { rows, .. } = c.shape else { continue };
        let all: BTreeSet<&str> = rows.iter().flat_map(|r| [r[0].as_str(), r[1].as_str()]).flatten().collect();
        for a in &all { for b in all.iter().filter(|b| *b != a) { out.entry(("cycle".into(), a.to_string())).or_insert(Said { certain: true, ..Default::default() }).answers.insert(b.to_string()); } }
    }
    if g.symbols().any(|(_, n)| n.name().eq_ignore_ascii_case("sink")) {
        // One question for each way to write the call; what a language has not finds nothing.
        for (of, call) in [("source", "sink($$$)"), ("source", "io::sink($$$)"), ("Source", "Sink($$$)"), ("Source", "io.Sink($$$)")] {
            if !g.symbols().any(|(_, n)| n.name() == of && (!call.contains("::") || n.path().ends_with(".rs"))) { continue }
            let q = format!("find data path from \"{of}\" to `{call}`");
            let r = ap.analyze("ask", serde_json::json!({ "query": q, "limit": 1_000_000 }).as_object().unwrap()).unwrap_or_else(|e| panic!("{q}: {e}"));
            let Shape::Table { rows, .. } = r.shape else { continue };
            for r in rows { let place = r[0].as_str().and_then(|s| s.rsplit(' ').next()).unwrap_or_default().to_string(); out.insert(("flow".into(), place), Said { answers: ["yes".to_string()].into(), certain: r.get(2).is_none_or(|c| c != "possibly"), call: false }); }
        }
    }
    for p in ["font-weight", "outline"].into_iter().filter(|_| g.files().any(|(_, n)| n.path().ends_with(".css"))) {
        for (facet, q) in [("declares", format!("find `{p}: $$$;` x, symbols s where x in s show s.path, s.line, s.name")), ("shaped", format!("find `.$C {{ $$$ {p}: $$$; $$$ }}` x show x.path, x.line"))] {
            let Shape::Table { rows, .. } = ap.analyze("ask", serde_json::json!({ "query": q, "limit": 1_000_000 }).as_object().unwrap()).unwrap().shape else { continue };
            for r in rows {
                let c = |i: usize| r[i].as_str().map_or(r[i].to_string(), String::from);
                let from = r.len() - if facet == "declares" { 3 } else { 2 };
                out.entry((facet.into(), format!("{}:{p}", c(from)))).or_insert(Said { certain: true, ..Default::default() }).answers.insert((from..r.len()).map(c).collect::<Vec<_>>().join(":"));
            }
        }
    }
    // Which types fit which interface, asked as everyone would.
    let r = ap.analyze("ask", serde_json::json!({ "query": "find types t, types u where t implements u and u.kind = \"interface\" and not t.kind = \"interface\" show t.path, t.line, t.name, u.path, u.line", "limit": 1_000_000 }).as_object().unwrap()).unwrap();
    let Shape::Table { rows, .. } = r.shape else { panic!("no table") };
    for r in rows {
        let c = |i: usize| r[i + 1].as_str().map_or(r[i + 1].to_string(), String::from);
        if !c(0).ends_with(".go") || c(0).split('/').next() != c(3).split('/').next() { continue }
        let sure = r.get(6).is_none_or(|x| x == "yes");
        let s = out.entry(("implements".into(), format!("{}:{}:{}", c(0), c(1), c(2)))).or_insert(Said { certain: true, ..Default::default() });
        s.answers.insert(format!("{}:{}", c(3), c(4))); s.certain &= sure;
    }
    let d = Dispatch::new(&g, &|l| ap.modules().semantics(l));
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
