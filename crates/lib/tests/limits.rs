//! `[limits]` in `aperture.toml` reaches the code that each limit holds back.

use aperture_lib::{Aperture, Options, read_config};
use serde_json::json;
use std::path::Path;

fn open(d: &Path, toml: &str) -> Result<Aperture, String> {
    std::fs::write(d.join("aperture.toml"), toml).unwrap();
    let c = read_config(d).map_err(|e| e.to_string())?;
    let a = Aperture::with(d, c, aperture_lib::modules(), aperture_lib::memory_stores(d)).map_err(|e| e.to_string())?;
    a.refresh().map_err(|e| e.to_string())?;
    Ok(a)
}
fn ask(a: &Aperture, q: &str) -> String {
    let p = json!({ "query": q });
    a.analyze("ask", p.as_object().unwrap()).map_or_else(|e| e.to_string(), |r| serde_json::to_string(&r).unwrap())
}

#[test]
fn every_limit_is_declared_well() {
    let all = aperture_lib::limits();
    for w in all.windows(2) { assert!(w[0].name < w[1].name, "{} twice", w[0].name); }
    for l in &all {
        assert!(l.least <= l.default && l.default <= l.most, "{}", l.name);
        assert!(l.name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') && l.about.ends_with('.'), "{}", l.name);
        assert!(l.most <= u32::MAX as u64 || l.name.starts_with("data_steps"), "{}", l.name);
    }
}

#[test]
fn mistakes_are_refused_with_a_reason() {
    let d = tempfile::tempdir().unwrap();
    let e = open(d.path(), "[limits]\ndata_step = 5\n").err().unwrap();
    assert!(e.contains("did you mean `data_steps`?"), "{e}");
    let e = open(d.path(), "[limits]\nnesting = 1\n").err().unwrap();
    assert!(e.contains("nesting = 1: this must be from 20 to 20000"), "{e}");
    assert!(open(d.path(), "[limits]\nnesting = \"many\"\n").is_err());
}

#[test]
fn a_limit_changes_what_it_says() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("a.ts"), "export function a(x: string, y: string) { return b(x) }\nexport function b(z: string) { return c(z) }\nexport function c(z: string) { return z }\nout(a(input(), ''))\n").unwrap();
    let paths = "find data path from `input()` to `out($_)`";
    let a = open(d.path(), "").unwrap();
    assert!(ask(&a, paths).contains("a.ts") && !ask(&a, paths).contains("stopped after"));
    assert_eq!(a.outline("a.ts").unwrap().len(), 3);

    let a = open(d.path(), "[limits]\ndata_steps = 2\nquery_rows = 2\nsignature_bytes = 20\n").unwrap();
    let said = ask(&a, paths);
    assert!(said.contains("stopped after 2 steps") && said.contains("`data_steps` under [limits]"), "{said}");
    let said = ask(&a, "find functions f");
    assert!(said.contains("more than 2 rows") && said.contains("`query_rows` under [limits]"), "{said}");
    assert!(serde_json::to_string(&a.outline("a.ts").unwrap()).unwrap().contains("export function a(x:…"));

    // Too large to be read as code.
    std::fs::write(d.path().join("b.ts"), format!("export function big() {{}}\n// {}\n", "x".repeat(2_000))).unwrap();
    assert!(open(d.path(), "[limits]\nfile_kb = 1\n").unwrap().outline("b.ts").map_or(true, |v| v.is_empty()));
    assert_eq!(open(d.path(), "").unwrap().outline("b.ts").unwrap().len(), 1);
}

/// Even if the thread that asks has a small stack.
#[test]
fn a_query_may_nest_as_deeply_as_its_limit_says() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("a.ts"), "export function a() {}\n").unwrap();
    for (toml, most) in [("", 60), ("[limits]\nquery_nesting = 200\n", 200)] {
        let a = open(d.path(), toml).unwrap();
        for before in ["(", "not (", "not "] {
            let levels = before.split_whitespace().map(|w| if w == "(" { 1 } else { w.len().div_ceil(3) }).sum::<usize>();
            let q = |n: usize| ask(&a, &format!("find functions f where {}f.exported{}", before.repeat(n), if before.contains('(') { ")".repeat(n) } else { String::new() }));
            assert!(!q(most / levels).contains("nested too deeply"), "{before} {most}");
            assert!(q(most / levels + 1).contains("nested too deeply"), "{before} {most}");
        }
        let sets = |n: usize| ask(&a, &format!("find functions f where f in {}\"a.ts\"{}", (0..n).map(|i| format!("(functions g{i} where g{i} in ")).collect::<String>(), ")".repeat(n)));
        assert!(!sets(most).contains("nested too deeply") && sets(most + 1).contains("nested too deeply"), "{}", sets(most));
    }
}

/// How many calls and names a path remembers.
#[test]
fn a_path_remembers_as_much_as_it_is_told_to() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("a.ts"), "\
function one(x: any) { return x }
function two(x: any) { return one(x) }
function three(x: any) { return two(x) }
three(input())
callee(three(''))
const o = { a: { b: { c: { d: input(), e: '' } } } }
name(o.a.b.c.e)
").unwrap();
    let found = |toml: &str, to: &str| { let a = open(d.path(), toml).unwrap(); let s = ask(&a, &format!("find data path from `input()` to `{to}($_)`")); s.matches("a.ts").count() > 0 };
    assert!(found("", "callee") && !found("[limits]\ndata_calls = 3\n", "callee"));
    // Told apart up to four names deep; with fewer both are one thing.
    assert!(!found("", "name") && found("[limits]\nobject_names = 3\n", "name"));
}

/// What the index holds depends on some limits, so it is made anew.
#[test]
fn an_index_on_disk_follows_its_limits() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("a.ts"), "export function a(first: string, second: string) {}\n").unwrap();
    let signature = |toml: &str| {
        std::fs::write(d.path().join("aperture.toml"), toml).unwrap();
        let a = Aperture::open(d.path(), Options::default()).unwrap();
        a.refresh().unwrap();
        serde_json::to_string(&a.outline("a.ts").unwrap()).unwrap()
    };
    assert!(signature("").contains("second"));
    assert!(!signature("[limits]\nsignature_bytes = 30\n").contains("second"));
    assert!(signature("").contains("second"));
}

/// With little memory everything goes to disk in many small parts. That must
/// not show: not in a node, a link or a search, nor after an edit.
#[test]
fn less_memory_gives_the_same_index() {
    let write = |d: &Path| for f in 0..300 {
        let calls = |i: usize| format!("export function value{f}_{i}(x: number) {{ return step{}(x) + {i} }}\n", (f + i) % 300);
        let body: String = (0..70).map(calls).collect();
        let next = (0..70).map(|i| (f + i) % 300).map(|n| format!("import {{ step{n} }} from './f{n}'\n")).collect::<String>();
        std::fs::write(d.join(format!("f{f}.ts")), format!("{next}export function step{f}(x: number) {{ return x }}\n{body}")).unwrap();
    };
    let look = |mb: u64| {
        let d = tempfile::tempdir().unwrap();
        write(d.path());
        std::fs::write(d.path().join("aperture.toml"), format!("[limits]\nmemory_mb = {mb}\n")).unwrap();
        let mut seen = vec![];
        for round in 0..3 {
            // Then an edit, then everything anew from the cache.
            if round == 1 { std::fs::write(d.path().join("f7.ts"), "import { step9 } from './f9'\nexport function step7(x: number) { return step9(x) }\n").unwrap(); }
            let a = Aperture::open(d.path(), Options::default()).unwrap();
            if round == 2 { a.rebuild().unwrap(); } else { a.refresh().unwrap(); }
            let g = a.code_graph().unwrap();
            let mut nodes: Vec<String> = g.nodes().filter(|n| n.1.path() != "aperture.toml").map(|n| format!("{:?}", n.1.row())).collect();
            let mut links: Vec<String> = g.all_edges().map(|e| format!("{:?}", e.row())).collect();
            nodes.sort();
            links.sort();
            let found: Vec<_> = ["step", "value 12", "x"].iter().map(|q| a.stores().text.search(q, &[], 50).unwrap().iter().map(|h| (h.id, h.score.to_bits())).collect::<Vec<_>>()).collect();
            seen.push((nodes, links, found));
        }
        seen
    };
    let (little, much) = (look(50), look(4_000));
    assert!(much[0].0.len() > 21_000 && much[0].1.len() > 60_000, "{} {}", much[0].0.len(), much[0].1.len());
    assert!(little[1].0 == little[2].0 && little[1].1 == little[2].1 && little[0].1 != little[1].1, "an edit differs from a new index");
    for (i, (a, b)) in little.iter().zip(&much).enumerate() { assert!(a.0 == b.0 && a.1 == b.1, "round {i}: another graph"); assert_eq!(a.2, b.2, "round {i}: another search"); }
}

/// Stopped work says so, keeps nothing, and the next one gets the whole answer.
#[test]
fn a_stopped_question_leaves_nothing_behind() {
    use aperture_lib::model::Progress;
    let d = tempfile::tempdir().unwrap();
    let many: String = (0..300).map(|i| format!("export function f{i}() {{ f{}() }}\n", (i * 7 + 1) % 300)).collect();
    std::fs::write(d.path().join("a.ts"), many).unwrap();
    let a = open(d.path(), "").unwrap();
    for q in ["find functions f where count(functions g where g calls+ f) > 3", "find functions f where f passes data to \"f1\""] {
        let p = json!({ "query": q });
        let over = Progress::default();
        over.stop();
        let e = a.analyze_with("ask", None, p.as_object().unwrap(), &over).unwrap_err().to_string();
        assert!(e.contains("stopped"), "{q}: {e}");
        assert_eq!(ask(&a, q), ask(&open(d.path(), "").unwrap(), q), "{q}");
    }
    let slow = Progress::default().within(1, "this took too long");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let e = a.analyze_with("ask", None, json!({ "query": "find functions f" }).as_object().unwrap(), &slow).unwrap_err().to_string();
    assert!(e.contains("this took too long"), "{e}");
}
