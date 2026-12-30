//! The shipped program, from the outside.

use protobuf::Message;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct P(tempfile::TempDir);
impl P {
    fn new(files: &[(&str, &str)]) -> Self { let p = P(tempfile::tempdir().unwrap()); p.write(files); p }
    fn root(&self) -> &Path { self.0.path() }
    fn write(&self, files: &[(&str, &str)]) {
        for (f, s) in files { let f = self.root().join(f); std::fs::create_dir_all(f.parent().unwrap()).unwrap(); std::fs::write(f, s).unwrap(); }
    }
    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_aperture"));
        // Never read or change the real list of trusted projects.
        c.arg("-C").arg(self.root()).arg("--auto-index").args(args).env("XDG_CONFIG_HOME", self.root().join(".aperture/cfg")).stdin(Stdio::null());
        c
    }
    fn raw(&self, args: &[&str]) -> (i32, String, String) {
        let o = self.cmd(args).output().unwrap();
        (o.status.code().unwrap_or(-1), String::from_utf8(o.stdout).unwrap(), String::from_utf8_lossy(&o.stderr).into())
    }
    fn json(&self, args: &[&str]) -> Value {
        let (c, o, e) = self.raw(&[&["--bare"], args].concat());
        assert!(c == 0, "{args:?}: exit {c}: {e}");
        serde_json::from_str(&o).unwrap_or_else(|x| panic!("{args:?}: {x}: {o}"))
    }
    fn git(&self, args: &[&str]) {
        let o = Command::new("git").arg("-C").arg(self.root()).args(["-c", "user.name=T", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "-c", "maintenance.auto=false"]).args(args).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
    fn commit(&self, m: &str) { self.git(&["add", "-A", "--", ".", ":!.aperture"]); self.git(&["commit", "-qm", m]); }
}
fn strs(v: &Value, k: &str) -> Vec<String> { v.as_array().unwrap().iter().map(|x| x[k].as_str().unwrap_or("").to_string()).collect() }

const LIB: &str = "pub fn alpha(a: u32) -> u32 {\n    // TODO: check overflow\n    a + 1\n}\npub fn beta() -> u32 { alpha(2) }\n";

#[test]
fn annotations_follow_the_code() {
    let p = P::new(&[("src/lib.rs", LIB)]);
    let a = p.json(&["annotate", "--kind", "invariant", "alpha", "never called with MAX"]);
    let id = a["id"].as_str().unwrap();
    p.json(&["annotate", "--kind", "note", "src/lib.rs", "file note"]);
    p.json(&["annotate", "--kind", "note", "src/lib.rs:2-3", "range note"]);
    p.json(&["annotate", "--kind", "note", ".", "project note"]);
    let status = |t: &str| p.json(&["annotations", t])[0]["status"].as_str().unwrap().to_string();
    assert_eq!(strs(&p.json(&["annotations"]), "status"), ["fresh"; 4]);
    assert_eq!(p.json(&["search", "never called"])[0]["line"], 1);
    // Reformatting and comments do not make a note stale; new behaviour does.
    p.write(&[("src/lib.rs", &LIB.replace("a + 1", "a  +  1 // plus").replace("pub fn beta", "\n\n\npub fn beta"))]);
    assert_eq!(status("alpha"), "fresh");
    p.write(&[("src/lib.rs", &LIB.replace("a + 1", "a + 2"))]);
    assert_eq!(status("alpha"), "stale");
    p.json(&["annotations", "--confirm", id]);
    assert_eq!(status("alpha"), "fresh");
    // Renamed, and moved to another file.
    p.write(&[("src/lib.rs", "pub fn beta() -> u32 { gamma(2) }\n"), ("src/m.rs", &LIB.replace("alpha", "gamma").replace("a + 1", "a + 2").replace("pub fn beta() -> u32 { gamma(2) }\n", ""))]);
    let g = p.json(&["annotations", "gamma"]);
    assert_eq!((g[0]["status"].as_str(), g[0]["path"].as_str()), (Some("moved"), Some("src/m.rs")));
    // Notes are not derived data: they outlive the index, and removal lasts.
    std::fs::remove_dir_all(p.root().join(".aperture/index")).unwrap();
    assert_eq!(p.json(&["annotations", "gamma"])[0]["body"], "never called with MAX");
    p.write(&[("src/m.rs", "")]);
    let all = p.json(&["annotations"]);
    assert_eq!(all.as_array().unwrap().iter().find(|x| x["id"] == id).unwrap()["status"], "orphaned");
    p.json(&["annotations", "--remove", id]);
    assert_eq!(p.json(&["annotations"]).as_array().unwrap().len(), 3);
}

#[test]
fn history_follows_renames_and_moves() {
    let p = P::new(&[("src/lib.rs", LIB)]);
    p.git(&["init", "-q"]);
    p.commit("one");
    p.write(&[("src/lib.rs", &LIB.replace("a + 1", "a + 2"))]);
    p.commit("two");
    p.write(&[("src/lib.rs", "pub fn beta() -> u32 { gamma(2) }\n"), ("src/m.rs", &LIB.replace("alpha", "gamma").replace("a + 1", "a + 2").replace("pub fn beta() -> u32 { gamma(2) }\n", ""))]);
    p.commit("three");
    let h = p.json(&["history", "gamma"]);
    assert_eq!((strs(&h, "summary"), strs(&h, "change")), (["three", "two", "one"].map(String::from).to_vec(), ["moved", "modified", "added"].map(String::from).to_vec()), "{h}");
    assert_eq!(p.json(&["blame", "src/lib.rs"])["commits"], 1);
    let d = p.json(&["diff", "HEAD~1", "HEAD"]);
    assert!(d.as_array().unwrap().iter().any(|x| x["change"] == "moved" && x["old_name"] == "alpha"), "{d}");
    let d = p.json(&["diff", "HEAD~1", "HEAD", "--only", "moved,removed", "-p", "src/m.rs", "-k", "function"]);
    assert!(!d.as_array().unwrap().is_empty() && d.as_array().unwrap().iter().all(|x| x["change"] == "moved" && x["kind"] == "function"), "{d}");
    assert_ne!(p.raw(&["diff", "HEAD~1", "--only", "shifted"]).0, 0);
    let b = p.json(&["backfill"]);
    assert_eq!(b["commits"], 3);
    assert_eq!(p.json(&["analyze", "trend"])["lines"][0]["points"].as_array().unwrap().len(), 3);
    p.json(&["backfill"]);
    assert_eq!(p.json(&["analyze", "trend"])["lines"][0]["points"].as_array().unwrap().len(), 3, "measuring again replaces");
    // A name that looks like an option must not reach git as one.
    assert_ne!(p.raw(&["diff", "--", "--output=/tmp/x", "HEAD"]).0, 0);
    p.write(&[("src/n.rs", "pub fn grows() {\n}\npub fn stays() {\n}\n")]);
    p.commit("four");
    p.write(&[("src/n.rs", "pub fn grows() {\n    a();\n    b();\n}\npub fn stays() {\n    a();\n}\n")]);
    let grew = |n: u32| p.json(&["-f", "json", "ask", &format!("find functions f where f.lines >= f.lines at \"HEAD\" + {n} show f.name")])["rows"].to_string();
    assert_eq!((grew(2), grew(3)), ("[[\"grows\"]]".into(), "[]".into()));
    std::fs::create_dir_all(p.root().join("src/deep")).unwrap();
    std::fs::rename(p.root().join("src/m.rs"), p.root().join("src/deep/m.rs")).unwrap();
    p.commit("five");
    let moved = |k: &[&str]| p.json(&[&["diff", "HEAD~1", "--only", "moved"], k].concat()).as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(moved(&[]), ["m.rs"]);
    assert!(moved(&["-k", "function"]).contains(&"gamma".to_string()));
    // What left a directory is gone from there, as with `git diff -- DIR`.
    let left = |only: &str, path: &str| p.json(&["diff", "HEAD~1", "--only", only, "-p", path]).as_array().unwrap().iter().map(|x| x["change"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!((left("removed", "src/m.rs"), left("added", "src/deep"), left("removed", "src")), (vec!["moved".to_string()], vec!["moved".to_string()], vec![]));
    let gamma = p.json(&["diff", "HEAD~1", "-k", "function"]).as_array().unwrap().iter().find(|x| x["name"] == "gamma").unwrap().clone();
    assert!(gamma.get("before").is_none() && gamma["after"].as_str().unwrap().contains("gamma"), "{gamma}");
}

/// `line, from, to, symbol, definition`
fn scip_index(docs: &[(&str, &[(i32, i32, i32, &str, bool)])]) -> Vec<u8> {
    use scip::types as s;
    let mut ix = s::Index::new();
    for (p, os) in docs {
        let mut d = s::Document::new();
        d.relative_path = p.to_string();
        for (l, a, b, sym, def) in *os {
            let mut o = s::Occurrence::new();
            // A negative line stands for the whole file of that many lines.
            (o.range, o.symbol, o.symbol_roles) = (if *l < 0 { vec![0, 0, -l, 0] } else { vec![*l, *a, *b] }, sym.to_string(), *def as i32);
            d.occurrences.push(o);
            if *def { let mut i = s::SymbolInformation::new(); i.symbol = sym.to_string(); d.symbols.push(i); }
        }
        ix.documents.push(d);
    }
    ix.write_to_bytes().unwrap()
}

#[test]
fn a_precise_index_joins_the_same_nodes() {
    // Both classes have `run`, so syntax cannot tell which one `x` is.
    let main = "import { mk } from './lib'\nconst x = mk()\nx.run()\n";
    let p = P::new(&[("lib.ts", "export class A { run() {} }\nexport class B { run() {} }\nexport function mk(): A { return new A() }\n"), ("main.ts", main)]);
    let before = p.json(&["refs", "A.run"]);
    let id = p.json(&["symbol", "A.run"])["symbol"]["id"].clone();
    let sym = "scip-typescript npm z 1 `lib.ts`/A#run().";
    std::fs::write(p.root().join("i.scip"), scip_index(&[("lib.ts", &[(0, 17, 20, sym, true)]), ("main.ts", &[(2, 2, 5, sym, false)])])).unwrap();
    let file = p.root().join("i.scip");
    p.json(&["import", file.to_str().unwrap()]);
    let after = p.json(&["refs", "A.run"]);
    assert!(before["by_confidence"]["exact"].is_null() && after["by_confidence"]["exact"] == 1, "{before}\n{after}");
    let s = p.json(&["symbol", "A.run"]);
    assert_eq!(s["symbol"]["id"], id, "one symbol seen twice, not two symbols");
    assert_eq!(s["views"], json!(["syntax", "scip"]));
    assert_eq!(p.json(&["refs", "B.run"])["total"], 0, "the exact answer replaces the guess");
    assert_eq!(p.json(&["goto", "main.ts:3:3"])[0]["qualified_name"], "A.run");
    // A module that is a file is that file, not one more symbol.
    std::fs::write(&file, scip_index(&[("lib.ts", &[(-3, 0, 0, "scip-typescript npm z 1 `lib.ts`/", true), (0, 17, 20, sym, true)]), ("main.ts", &[(2, 2, 5, sym, false), (0, 19, 26, "scip-typescript npm z 1 `lib.ts`/", false)])])).unwrap();
    p.json(&["import", file.to_str().unwrap()]);
    assert!(p.json(&["query", "MATCH (n:Node) WHERE n.kind = 1 AND n.views = 4 RETURN n.qname AS q"]).as_array().unwrap().is_empty());
    assert_eq!(p.json(&["query", "MATCH (a)-[r:REFERENCES]->(b:Node) WHERE b.kind = 0 AND r.view = 2 RETURN b.path AS p"])[0]["p"], "lib.ts");
    // An edit retires that file's precise facts instead of misplacing them.
    p.write(&[("main.ts", &format!("\n\n{main}"))]);
    assert!(p.json(&["refs", "A.run"])["by_confidence"]["exact"].is_null());
    std::fs::write(&file, b"not an index").unwrap();
    assert_ne!(p.raw(&["import", file.to_str().unwrap()]).0, 0);
}

/// What a compiler says of the present files must not look like a change.
#[test]
fn a_precise_index_is_no_change() {
    let main = "import { mk } from './lib'\nconst x = mk()\nx.run()\n";
    let p = P::new(&[("lib.ts", "export class A { run() {} }\nexport class B { run() {} }\nexport function mk(): A { return new A() }\n"), ("main.ts", main), ("far.ts", "import { mk } from 'odd:lib'\nexport const y = mk()\n")]);
    p.git(&["init", "-q"]);
    p.commit("one");
    let sym = "scip-typescript npm z 1 `lib.ts`/A#run().";
    let (file_sym, mk) = ("scip-typescript npm z 1 `lib.ts`/", "scip-typescript npm z 1 `lib.ts`/mk().");
    // Only the index knows that `far.ts` depends on `lib.ts`.
    let file = p.root().join("i.scip");
    std::fs::write(&file, scip_index(&[("lib.ts", &[(-3, 0, 0, file_sym, true), (0, 17, 20, sym, true), (2, 16, 18, mk, true)]), ("main.ts", &[(2, 2, 5, sym, false)]), ("far.ts", &[(0, 19, 28, file_sym, false), (0, 9, 11, mk, false), (1, 17, 19, mk, false)])])).unwrap();
    p.json(&["import", file.to_str().unwrap()]);
    let links = p.json(&["analyze", "dependencies", "depth=0"]).to_string();
    assert_eq!(links.matches("\"to\"").count(), 2, "{links}");
    for id in ["imports-changed", "reach-grew", "copies-removed", "complexity-changed", "api-changes", "lost-uses"] {
        let r = p.json(&["analyze", id, "from=HEAD"]);
        assert_eq!(r.get("rows").or(r.get("items")), Some(&json!([])), "{id}: {r}");
    }
    let r = p.json(&["analyze", "measures", "from=HEAD"]);
    assert!(r["rows"].as_array().unwrap().iter().all(|r| r[1] == r[2]) && r["notes"].to_string().contains("syntax alone"), "{r}");
}

/// Ends the server even when the test fails.
struct Running(Child);
impl Drop for Running { fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); } }

#[test]
fn a_server_keeps_precise_data_fresh_without_making_anyone_wait() {
    let sym = "scip-typescript npm z 1 `lib.ts`/A#run().";
    let lib = "export class A { run() {} }\nexport class B { run() {} }\nexport function mk(): A { return new A() }\n";
    let main = "import { mk } from './lib'\nexport function go() {\n  const x = mk()\n  x.run()\n}\n";
    // Stands in for a compiler that needs a while.
    let toml = "[precise]\nquiet_seconds = 0\n[[indexer]]\nname = \"fake\"\ncommand = [\"sh\", \"-c\", \"echo x >> .aperture/runs; sleep 1.5; cp .aperture/next.scip {output}\"]\nextensions = [\"ts\"]\n";
    let p = P::new(&[("lib.ts", lib), ("main.ts", main), ("aperture.toml", toml), (".aperture/runs", "")]);
    let next = |line: i32| std::fs::write(p.root().join(".aperture/next.scip"), scip_index(&[("lib.ts", &[(0, 17, 20, sym, true)]), ("main.ts", &[(line, 4, 7, sym, false)])])).unwrap();
    next(3);
    let runs = || std::fs::read_to_string(p.root().join(".aperture/runs")).unwrap().lines().count();
    // Without trust nothing of the project runs.
    assert_ne!(p.raw(&["precise"]).0, 0);
    let _s = Running(p.cmd(&["--trust", "serve"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    let wait = |what: &str, ok: &dyn Fn() -> bool| { let t = std::time::Instant::now(); while !ok() { assert!(t.elapsed().as_secs() < 40, "waited too long until {what}: {}", p.json(&["status"])["indexers"]); std::thread::sleep(std::time::Duration::from_millis(50)); } };
    let state = || p.json(&["status"])["indexers"][0]["state"].as_str().unwrap_or("").to_string();
    wait("it runs", &|| state() == "running");
    assert!(p.json(&["refs", "A.run"])["total"].as_u64().is_some());
    assert_eq!(state(), "running", "the question did not wait for it");
    wait("it is done", &|| state() == "fresh");
    assert_eq!((p.json(&["refs", "A.run"])["by_confidence"]["exact"].clone(), runs()), (json!(1), 1));
    // Lines added above: the link moves along at once, but is no longer proof.
    next(5);
    p.write(&[("main.ts", &format!("// one\n// two\n{main}"))]);
    let r = p.json(&["refs", "A.run"]);
    assert_eq!((&r["references"][0]["line"], &r["references"][0]["view"], &r["references"][0]["confidence"]), (&json!(6), &json!("scip"), &json!("scoped")), "{r}");
    wait("it ran again", &|| runs() == 2 && state() == "fresh");
    assert_eq!(p.json(&["refs", "A.run"])["by_confidence"]["exact"], 1);
    // Nothing changed, so nothing runs; other files do not matter.
    p.write(&[("notes.md", "hello")]);
    p.json(&["status"]);
    std::thread::sleep(std::time::Duration::from_millis(900));
    assert_eq!((runs(), state()), (2, "fresh".to_string()));
}

fn layered() -> P {
    P::new(&[
        ("aperture.toml", "[[layer]]\nname = \"ui\"\npaths = [\"ui/**\"]\nmay_use = [\"core\"]\n[[layer]]\nname = \"core\"\npaths = [\"core/**\"]\n"),
        ("ui/view.ts", "import { load } from '../core/load'\nexport function view() { return load() }\n"),
        ("core/load.ts", "import { view } from '../ui/view'\nimport type { T } from '../ui/types'\nexport function load() { return view() }\n"),
        ("ui/types.ts", "export type T = 1\n"),
    ])
}

#[test]
fn layering_is_enforced() {
    let p = layered();
    let r = p.json(&["analyze", "layering"]);
    let at: Vec<_> = r["items"].as_array().unwrap().iter().map(|i| (i["at"]["path"].as_str().unwrap().to_string(), i["at"]["line"].as_u64().unwrap())).collect();
    assert_eq!(at, [("core/load.ts".to_string(), 1), ("core/load.ts".to_string(), 2)], "{r}");
    assert_eq!(p.raw(&["analyze", "layering", "--check"]).0, 4);
    let s: Value = serde_json::from_str(&p.raw(&["-f", "sarif", "analyze", "layering"]).1).unwrap();
    assert_eq!((s["version"].as_str(), s["runs"][0]["results"].as_array().unwrap().len()), (Some("2.1.0"), 2));
    let c = p.json(&["analyze", "cycles"]);
    assert_eq!(c["items"].as_array().unwrap().len(), 1, "{c}");
    // A circle that leaves the directory is one of the directory too; and of
    // a directory that is not there nothing good is said.
    for a in ["cycles", "directory-cycles"] {
        assert_eq!(p.json(&["analyze", a, "path=core"])["items"].as_array().unwrap().len(), 1, "{a}");
        let (code, _, err) = p.raw(&["analyze", a, "path=cores"]);
        assert!(code == 3 && err.contains("no file or directory \"cores\""), "{code} {err}");
    }
    p.write(&[("core/load.ts", "export function load() { return 1 }\n")]);
    assert_eq!(p.raw(&["analyze", "layering", "--check"]).0, 0);
}

/// Notes are advice, in a report of their own as well as in a part of one.
#[test]
fn notes_do_not_fail_a_check() {
    let p = layered();
    let toml = std::fs::read_to_string(p.root().join("aperture.toml")).unwrap_or_default();
    for (severity, code) in [("note", 0), ("warning", 4)] {
        p.write(&[("aperture.toml", &format!("{toml}\n[[rule]]\nid = 'loads'\nlanguage = 'typescript'\nseverity = '{severity}'\npattern = 'export function $F($$$) {{ $$$ }}'\nmessage = 'a function'\n")), ("core/more.ts", "export function more() { return 1 }\n")]);
        let r = p.json(&["analyze", "rules"]);
        assert!(!r["items"].as_array().unwrap().is_empty(), "{r}");
        assert_eq!(p.raw(&["analyze", "rules", "--check"]).0, code, "{severity}");
    }
}

#[test]
fn every_analysis_renders_everywhere() {
    let p = layered();
    p.write(&[("a/x.py", "import os\n# TODO: <b>&\"quotes\"\ndef f(a, b):\n    for i in a:\n        if i and b: g([i for i in a])\ndef g(x): return x\n"), ("odd <&\"name>.ts", "export function odd() { for (;;) { new Map() } }\n")]);
    p.write(&[("test/load.test.ts", "import { load } from '../core/load'\nload()\n"), ("lcov.info", "SF:a/x.py\nDA:1,0\nend_of_record\n"), ("aperture.toml", &format!("coverage = ['lcov.info']\n{}\n[[rule]]\nid = '<b>\"'\nlanguage = 'python'\npattern = 'def $F($$$): pass'\nmessage = '<b>|\"'\n[[rule]]\nid = 'most'\nquery = 'find files f'\nat_most = 1\nmessage = '<b>'\n", std::fs::read_to_string(p.root().join("aperture.toml")).unwrap()))]);
    p.git(&["init", "-q"]);
    p.commit("one | <two> \"three\"");
    p.write(&[("a/x.py", "def f(): pass\n")]);
    p.commit("two");
    p.json(&["backfill"]);
    p.write(&[("report.sarif", &p.raw(&["-f", "sarif", "analyze", "rules"]).1)]);
    // One needs a compiler, which has a test of its own.
    let names: Vec<String> = strs(&p.json(&["analyze"]), "id").into_iter().filter(|n| n != "floating-promises").collect();
    assert!(names.len() >= 19, "{names:?}");
    std::thread::scope(|s| for n in &names { let p = &p; s.spawn(move || {
        let args: Vec<&str> = match n.as_str() { "similar" => vec!["analyze", n, "snippet=def h(q): return q", "language=python"], "reported" => vec!["analyze", n, "file=report.sarif"], "impact" => vec!["analyze", n, "target=load"], "connection" => vec!["analyze", n, "path=core"], "pattern" => vec!["analyze", n, "pattern=function $F($$$) { $$$ }", "language=typescript"], _ => vec!["analyze", n] };
        for f in ["json", "text", "markdown", "csv", "mermaid", "dot", "svg", "sarif"] {
            let (c, o, e) = p.raw(&[&["-f", f][..], &args].concat());
            // A shape may have no drawing in some format, but must say so.
            if c != 0 { assert!(c == 2 && e.contains("cannot show this result; try"), "{n} as {f}: exit {c}: {e}"); continue; }
            assert!(!o.trim().is_empty(), "{n} as {f}");
            if f == "json" || f == "sarif" { serde_json::from_str::<Value>(&o).unwrap(); }
            if f == "svg" { assert!(o.starts_with("<svg") && !o.contains("<b>") && !o.contains("NaN") && !o.contains("inf"), "{n}: {o}"); }
        }
    }); });
}

#[test]
fn plugins_need_trust_and_fail_alone() {
    let good = include_str!("../../../examples/plugins/todo_count.py");
    let toml = "[[plugin]]\nname='good'\ncommand=['python3','p.py']\n[[plugin]]\nname='bad'\ncommand=['sh','-c','exit 3']\n";
    let p = P::new(&[("a.py", "# TODO: x\n\n# TODO: y\nz = 1  # TODO z\n"), ("p.py", good), ("aperture.toml", toml)]);
    let (_, o, e) = p.raw(&["analyze"]);
    assert!(!o.contains("todo-count") && e.contains("not trusted"), "{e}");
    let (c, o, e) = p.raw(&["--trust", "--bare", "analyze", "todo-count"]);
    assert!(c == 0 && e.contains("bad"), "{e}");
    assert_eq!(serde_json::from_str::<Value>(&o).unwrap()["items"][0]["value"].as_f64(), Some(3.0), "{o}");
    assert_eq!(p.raw(&["trust"]).0, 0);
    assert!(p.raw(&["analyze"]).1.contains("todo-count"));
    // Approval covers the commands that were reviewed, not later ones.
    p.write(&[("aperture.toml", &toml.replace("p.py", "./p.py"))]);
    assert!(!p.raw(&["analyze"]).1.contains("todo-count"));
}

#[test]
fn plugins_take_part_in_reviews_and_scores() {
    let toml = "[[plugin]]\nname='words'\ncommand=['python3','words.py']\n[[plugin]]\nname='late'\ncommand=['python3','late.py']\n[[signal]]\nid='late'\nof='change'\nanalysis='late-commits'\nweight=0.5\n";
    let p = P::new(&[("a.py", "def pay():\n    return 1\n"), ("words.py", include_str!("../../../examples/plugins/risky_words.py")), ("late.py", include_str!("../../../examples/plugins/late_commits.py")), ("aperture.toml", toml)]);
    p.git(&["init", "-q"]);
    p.commit("one");
    p.write(&[("a.py", "def pay():\n    return 2\n")]);
    let (c, o, e) = p.raw(&["--trust", "--bare", "review", "--check"]);
    assert_eq!(c, 4, "{e}");
    let r: Value = serde_json::from_str(&o).unwrap();
    let all = r["sections"].as_array().unwrap();
    assert!(all[0]["rows"].as_array().unwrap().iter().any(|r| r[0] == "late" && r[1].is_u64()), "{o}");
    assert!(all.iter().any(|s| s["items"][0]["rule"] == "risky-words"), "{o}");
    // Untrusted, neither runs. The review still answers, and says so.
    let (_, o, e) = p.raw(&["--bare", "review"]);
    assert!(e.contains("not trusted") && o.contains("late-commits") && !o.contains("risky-words"), "{o} {e}");
}

#[test]
fn a_plugin_adds_a_word_to_queries() {
    let toml = "[[plugin]]\nname='owners'\ncommand=['python3','owners.py']\n[[fact]]\nword='team'\nof='file'\ntype='text'\nanalysis='code-owners'\nfield='team'\notherwise='nobody'\n";
    let p = P::new(&[("pay/a.py", "def charge():\n    return 1\n"), ("web/b.py", "from pay.a import charge\ndef page():\n    return charge()\n"), ("CODEOWNERS", "# who\npay/ @payments\n"),
        ("owners.py", include_str!("../../../examples/plugins/code_owners.py")), ("aperture.toml", toml)]);
    let ask = |trust: &str, q: &str| p.raw(&[trust, "--bare", "-f", "json", "ask", q]);
    let (c, o, e) = ask("--trust", "find functions f, functions g where f calls g and f.file.team != g.file.team show f.name, f.file.team, g.file.team");
    assert_eq!(c, 0, "{e}");
    assert_eq!(serde_json::from_str::<Value>(&o).unwrap()["rows"], serde_json::json!([["charge pay/a.py:1", "page", "nobody", "@payments"]]), "{o}");
    // A name that no file has is a mistake, not an empty answer.
    let (c, _, e) = ask("--trust", "find files f where f.team = \"@paymnts\"");
    assert!(c != 0 && e.contains("try: \"@payments\""), "{e}");
    assert!(p.raw(&["ask"]).1.contains("`team`"));
    let (c, _, e) = ask("--ephemeral", "find files f where f.team = \"@payments\"");
    assert!(c != 0 && e.contains("is this project trusted?"), "{e}");
}

#[test]
fn plugins_can_ask_whatever_a_built_in_report_can() {
    let toml = "[[plugin]]\nname='hh'\ncommand=['python3','hh.py']\n[[plugin]]\nname='self'\ncommand=['python3','self.py']\n[[plugin]]\nname='lost'\ncommand=['python3','lost.py']\n";
    let needs = |id: &str, of: &str| format!("import json, sys\nr = json.load(sys.stdin)\njson.dump({{'manifest': {{'id': '{id}', 'question': '?', 'needs': {{'x': {{'analysis': '{of}'}}}}}}}}, sys.stdout)\n");
    let p = P::new(&[("a.py", "def deep(a):\n    if a:\n        for b in a:\n            if b:\n                return b\ndef flat(a):\n    return a\n"),
        ("hh.py", include_str!("../../../examples/plugins/hot_and_hard.py")), ("self.py", &needs("me", "me")), ("lost.py", &needs("lost", "no-such")), ("aperture.toml", toml)]);
    p.git(&["init", "-q"]);
    p.commit("one");
    // Its own parameter reaches the query.
    let names = |above: &str| { let (c, o, e) = p.raw(&["--trust", "--bare", "analyze", "hot-and-hard", above]); assert_eq!(c, 0, "{e}"); strs(&serde_json::from_str::<Value>(&o).unwrap()["items"], "label") };
    assert_eq!(names("above=4"), ["deep"]);
    assert_eq!(names("above=1000"), [""; 0]);
    let (c, _, e) = p.raw(&["--trust", "analyze", "me"]);
    assert!(c != 0 && e.contains("contains itself"), "{e}");
    let (c, _, e) = p.raw(&["--trust", "analyze", "lost"]);
    assert!(c != 0 && e.contains("no-such"), "{e}");
}

/// What an analysis is about needs no name, also for a plugin, and a value of
/// the wrong sort is called by its own.
#[test]
fn an_analysis_takes_its_subject_first() {
    let about = "import json, sys\nr = json.load(sys.stdin)\nm = {'id': 'about', 'question': '?', 'subject': 'what', 'params': [{'name': 'what', 'help': '', 'default': '', 'takes': 'symbol'}]}\njson.dump({'manifest': m} if r['op'] == 'manifest' else {'report': {'title': r['params']['what'], 'shape': 'table', 'columns': [], 'rows': []}}, sys.stdout)\n";
    let p = P::new(&[("src/a.ts", "import { b } from './b';\nexport function a() { return b() }\n"), ("src/b.ts", "import { a } from './a';\nexport function b() { return a() }\n"), ("lib/c.ts", "export const c = 1;\n"),
        ("about.py", about), ("aperture.toml", "[[plugin]]\nname='about'\ncommand=['python3','about.py']\n")]);
    p.git(&["init", "-q", "-b", "main"]);
    p.commit("one");
    let run = |a: &[&str]| p.raw(&[&["--trust", "--bare", "analyze"][..], a].concat());
    let found = |a: &[&str]| { let (c, o, e) = run(a); assert_eq!(c, 0, "{e}"); serde_json::from_str::<Value>(&o).unwrap()["items"].as_array().unwrap().len() };
    assert_eq!((found(&["cycles", "src"]), found(&["cycles", "lib"]), found(&["cycles", "path=src"])), (1, 0, 1));
    assert_eq!(strs(&serde_json::from_str::<Value>(&run(&["impact", "src/b.ts#b", "depth=1"]).1).unwrap()["items"], "label"), ["a"]);
    // The plugin gets the id of the symbol, though it knows nothing of names.
    let id = p.json(&["symbol", "b"])["symbol"]["id"].as_str().unwrap().to_string();
    assert_eq!(serde_json::from_str::<Value>(&run(&["about", "b"]).1).unwrap()["title"].as_str(), Some(id.as_str()));
    for (a, says) in [(&["cycles", "main"][..], "is a revision; `path` of cycles takes a path"), (&["api-changes", "src"], "is a path; `from` of api-changes takes a revision"), (&["cycles", "src", "path=lib"], "both `src` and `path`"), (&["signals", "src"], "signals is not about one thing"), (&["cycles", "nowhere"], "no file or directory")] {
        let (c, _, e) = run(a);
        assert!(c != 0 && e.contains(says), "{a:?}: {e}");
    }
    // Found from the files, and said.
    let o = run(&["pattern", "return $X()"]).1;
    assert!(o.contains("Read as typescript") && o.contains("src/a.ts") && o.contains("src/b.ts"), "{o}");
}

/// Whoever does not know a name is told what there is, in words.
#[test]
fn what_can_be_asked_is_found() {
    let check = "id='logs'\nquestion='Where does code log?'\nwords=['printing']\npart_of=['problems']\n[[rule]]\nid='console'\nseverity='error'\nmessage='say $M through the logger'\nquery='find `console.log($M)` x'\n[[rule.example]]\nfile='a.ts'\ncode='''\nconsole.log(1) // found\nconsole.warn(1)\n'''\n";
    let p = P::new(&[("src/a.ts", "export function a() { return 1 }\nexport function b() { return 2 }\n"), ("logs.toml", check), ("aperture.toml", "check_files = ['logs.toml']\n")]);
    p.git(&["init", "-q", "-b", "main"]);
    p.commit("one");
    let run = |a: &[&str]| p.raw(a);
    assert!(String::from_utf8(Command::new(env!("CARGO_BIN_EXE_aperture")).output().unwrap().stdout).unwrap().contains("What did my change do, what may it break?"));
    let list = run(&["analyze"]).1;
    // A project's own check stands in the list like any other.
    for s in ["What did my change do?\n", "\n  cycles ", "This project's own\n  logs "] { assert!(list.contains(s), "{s}: {list}"); }
    let page = run(&["analyze", "logs", "--help"]).1;
    assert!(page.contains("find `console.log($M)` x") && page.contains("Part of: problems"), "{page}");
    for (words, id) in [("which import should I cut", "cycles"), ("duplicated code", "clones"), ("cycels", "cycles"), ("dead code", "unused"), ("printing", "logs")] {
        let (c, out, e) = run(&["analyze", words]);
        // Several words are a search and succeed; one is a name, and wrong.
        if words.contains(' ') { assert!(c == 0 && out.contains(&format!("  aperture analyze {id} ")), "{words}: {out}{e}"); } else { assert!(c == 3 && e.contains(&format!("\n  {id} ")), "{words}: {e}"); }
    }
    // So is a command that does not exist, or a question where one belongs.
    for (words, line) in [("who_calls", "aperture callers "), ("cycels", "aperture analyze cycles "), ("Is there duplicated code?", "aperture analyze clones "), ("printing", "aperture analyze logs ")] {
        let (c, _, e) = run(&[words]);
        assert!(c == 2 && e.contains(&format!("\n  {line}")), "{words}: {e}");
    }
    // Plain words get the parts of the language they are about, and what answers them already.
    let (c, out, e) = run(&["ask", "Is there duplicated code?"]);
    assert!(c == 0 && out.contains("aperture analyze clones ") && out.contains("find functions") && !out.contains("analyze ask "), "{out}{e}");
    // A slip in a query is still a slip in a query.
    assert!(run(&["ask", "find functions f were f.lines > 3"]).2.contains("this query cannot be run"));
    assert!(run(&["--help"]).1.starts_with("What did my change do"));
    // Rules can be tried on what they say of themselves.
    assert!(run(&["-f", "text", "analyze", "logs", "examples=true"]).1.contains("All 1 examples hold."));
    // An edit to the check counts at once, and its findings belong to a review.
    std::fs::write(p.root().join("logs.toml"), check.replace("console.warn(1)", "console.warn(1) // found")).unwrap();
    assert!(run(&["-f", "text", "analyze", "logs", "examples=true"]).1.contains("is not found, and should be: console.warn(1)"));
    std::fs::write(p.root().join("src/a.ts"), "export function a() { console.log(1); return 1 }\nexport function c() { return 2 }\n").unwrap();
    for part in ["problems", "logs"] { let (_, o, e) = run(&["-f", "text", "review", "--only", part]); assert!(o.contains("through the logger"), "{part}: {o}{e}"); }
    assert!(run(&["review", "--only", "unused"]).2.contains("part `unused` of review; there are: "));
}
/// Every hint is a command that runs, on the answer that gave it.
#[test]
fn hints_can_be_followed() {
    let p = P::new(&[("src/a.ts", "export function a(x: number) { if (x > 1) { return 1 } return 2 }\n")]);
    p.git(&["init", "-q", "-b", "main"]);
    p.commit("one");
    p.git(&["checkout", "-qb", "work"]);
    std::fs::write(p.root().join("src/a.ts"), "export function other(x: string) { return x + x }\n// two\n").unwrap();
    p.commit("two");
    for (args, says) in [(&["ask", "find functions f new since \"main\""][..], "changed-symbols from=main"), (&["-f", "text", "analyze", "risk"], "function-hotspots path=src/a.ts")] {
        let (c, o, e) = p.raw(args);
        let hint = o.lines().find_map(|l| l.strip_prefix("next: aperture ")).unwrap_or_else(|| panic!("{args:?}: {c}: {o}{e}"));
        assert!(hint.contains(says), "{hint}");
        // The command ends where the reason begins.
        let next: Vec<&str> = hint.split("   ").next().unwrap().split(' ').collect();
        assert_eq!(p.raw(&next).0, 0, "{hint}");
    }
    // Nothing found, nothing to follow.
    assert!(!p.raw(&["ask", "find functions f where f.lines > 99 new since \"main\""]).1.contains("next: "));
}
/// More to choose from is harder to choose from. Whoever adds a command or an
/// analysis changes these numbers, and says why.
#[test]
fn the_surface_has_a_budget() {
    let p = P::new(&[("src/lib.rs", LIB)]);
    let help = p.raw(&["--help"]).1;
    let commands = help.split("Commands:\n").nth(1).unwrap().split("\n\n").next().unwrap().lines().filter(|l| l.starts_with("  ") && !l.starts_with("   ")).count();
    let analyses = p.json(&["-f", "json", "analyze"]);
    let own = analyses.as_array().unwrap().iter().filter(|m| m["part_of"].as_array().is_none_or(|v| v.is_empty())).count();
    // `floating-promises`: only the compiler can tell what is a promise.
    // `copied-passages`: `clones` compares whole functions, and agents copy
    // parts of them.
    // `predicates` exposes typed schemas and the evidence behind query words.
    assert_eq!((commands, own), (36, 37));
}

/// What ties two directories, the rule that a connection prints, and what a
/// review says when a change breaks it.
#[test]
fn a_connection_becomes_a_budget() {
    let p = P::new(&[("db/client.ts", "export function query(s: string) { return s }\nexport function close() {}\n"), ("db/orders.ts", "export function insert(o: number) { return o }\n"),
        ("server/a.ts", "import { query } from '../db/client';\nexport const a = () => query('x') + query('y');\n"), ("server/a.test.ts", "import { insert } from '../db/orders';\ninsert(1);\n"), ("web/w.ts", "import { a } from '../server/a';\na();\n")]);
    p.git(&["init", "-q", "-b", "main"]);
    let c = p.json(&["deps", "server", "db"]);
    assert_eq!(c["title"], "server uses 1 file of db through 1 name, 2 times", "{c}");
    assert_eq!(c["rows"], json!([["db/client.ts:1", "query", "server/a.ts:2", 2, ""]]));
    let notes = c["notes"].to_string();
    assert!(notes.contains("1 more name is used by test code alone (tests=true)"), "{notes}");
    assert_eq!(p.json(&["deps", "server", "db", "--tests"])["title"], "server uses 2 files of db through 2 names, 3 times");
    assert_eq!(p.json(&["deps", "db", "server", "--reverse"])["title"], c["title"]);
    let part = |a: &[&str]| p.json(a)["rows"].as_array().unwrap().iter().map(|r| r[0].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!((part(&["deps", "server"]), part(&["deps", "server", "--reverse"])), (vec!["db".to_string()], vec!["web".to_string()]));
    let rule = c["notes"].as_array().unwrap().iter().find_map(|n| Some(n.as_str()?.split_once("aperture.toml:\n\n")?.1)).unwrap();
    p.write(&[("aperture.toml", rule)]);
    p.commit("one");
    let budgets = |a: &[&str]| p.json(&[&["analyze", "budgets"][..], a].concat());
    let b = budgets(&[]);
    assert_eq!((b["items"].as_array().unwrap().len(), b["notes"][0].as_str()), (0, Some("server-uses-db: 1, at most 1.")), "{b}");
    // Not one of the project's plain rules, unless it is named.
    assert_eq!(p.json(&["analyze", "rules", "rule=server-uses-db"])["items"].as_array().unwrap().len(), 1);
    assert_eq!(p.json(&["analyze", "rules"])["items"].as_array().unwrap().len(), 0);
    p.write(&[("server/b.ts", "import { insert } from '../db/orders';\nexport const b = () => insert(2);\n")]);
    let found = |v: &Value| v["items"].as_array().unwrap().iter().filter(|f| f["rule"] == "server-uses-db").map(|f| (f["at"]["path"].as_str().unwrap().to_string(), f["message"].as_str().unwrap().to_string())).collect::<Vec<_>>();
    let says = ("db/orders.ts".to_string(), "server may use at most 1 file of db (2 found, at most 1, 1 before; new: db/orders.ts)".to_string());
    // The file that is newly used is not one that the change touched.
    assert_eq!(found(&p.json(&["analyze", "problems"])), [says.clone()]);
    assert_eq!(found(&budgets(&["from=HEAD"])), [says]);
    // Broken before, and no worse now: nothing for this change.
    p.commit("two");
    p.write(&[("server/b.ts", "import { insert } from '../db/orders';\nexport const b = () => insert(3);\n")]);
    assert_eq!((found(&p.json(&["analyze", "problems"])).len(), found(&budgets(&[])).len()), (0, 1));
}

/// Cutting what `cycles` says to cut ends the circle.
#[test]
fn the_suggested_cut_ends_the_cycle() {
    let p = P::new(&[("a/a.ts", "import { b } from '../b/b';\nexport const a = () => b();\nexport const x = 1;\n"), ("b/b.ts", "import { c } from '../c/c';\nexport const b = () => c();\n"),
        ("c/c.ts", "import { x } from '../a/a';\nimport { b } from '../b/b';\nexport const c = () => x + (b as any);\n")]);
    let circles = |a: &[&str]| p.json(&[&["analyze", "cycles"][..], a].concat())["items"].as_array().unwrap().len();
    let found = p.json(&["analyze", "cycles"]);
    assert_eq!((found["items"].as_array().unwrap().len(), found["next"]["params"]["view"].as_str()), (1, Some("cuts")));
    let cuts = p.json(&["analyze", "cycles", "view=cuts"]);
    let s = &cuts["sections"][0];
    assert_eq!(s["rows"][0], json!(["b/b.ts", "c/c.ts", 1, "none", "c", "in the smallest set"]), "{cuts}");
    assert!(s["notes"][0].as_str().unwrap().starts_with("1 of its 4 dependencies end this cycle: proven"), "{cuts}");
    assert_eq!((circles(&["without=b/b.ts -> c/c.ts"]), circles(&["without=a/a.ts -> b/b.ts"]), circles(&["depth=1"]), circles(&["depth=1", "move=c/c.ts -> b"])), (0, 1, 1, 1));
    assert_eq!(circles(&["depth=1", "move=c -> b, a -> b"]), 0);
    for (a, says) in [("without=a/a.ts -> c/c.ts", "to leave out"), ("without=a/a.ts", "write it as `a -> b`"), ("move=a -> b", "needs `depth`")] {
        let (c, _, e) = p.raw(&["analyze", "cycles", a]);
        assert!(c != 0 && e.contains(says), "{a}: {e}");
    }
    p.write(&[("b/b.ts", "export const b = () => 1;\n")]);
    assert_eq!(circles(&[]), 0);
}

struct Mcp { p: Child, i: ChildStdin, o: BufReader<ChildStdout>, n: u64 }
impl Mcp {
    fn new(p: &P) -> Self {
        let mut c = p.cmd(&["mcp"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut m = Mcp { i: c.stdin.take().unwrap(), o: BufReader::new(c.stdout.take().unwrap()), p: c, n: 0 };
        assert_eq!(m.rpc("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } }))["result"]["protocolVersion"], "2025-06-18");
        writeln!(m.i, "{}", json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).unwrap();
        m
    }
    fn line(&mut self) -> Value { let mut l = String::new(); self.o.read_line(&mut l).unwrap(); serde_json::from_str(&l).unwrap_or_else(|e| panic!("{e}: {l:?}")) }
    fn rpc(&mut self, m: &str, p: Value) -> Value {
        self.n += 1;
        writeln!(self.i, "{}", json!({ "jsonrpc": "2.0", "id": self.n, "method": m, "params": p })).unwrap();
        let r = self.line();
        assert_eq!(r["id"], self.n);
        r
    }
    fn tool(&mut self, n: &str, a: Value) -> (bool, String) { let r = self.rpc("tools/call", json!({ "name": n, "arguments": a })); (r["result"]["isError"] == true, r["result"]["content"][0]["text"].as_str().unwrap_or_else(|| panic!("{r}")).into()) }
}
impl Drop for Mcp { fn drop(&mut self) { let _ = self.p.kill(); let _ = self.p.wait(); } }

#[test]
fn mcp_speaks_the_protocol() {
    let p = P::new(&[("src/lib.rs", LIB)]);
    let mut m = Mcp::new(&p);
    let t = m.rpc("tools/list", json!({}));
    assert_eq!(t["result"]["tools"].as_array().unwrap().len(), 11);
    for (n, a, want) in [("outline", json!({ "path": "src/lib.rs" }), "alpha"), ("read", json!({ "target": "alpha" }), "a + 1"), ("search", json!({ "query": "overflow" }), "TODO"), ("symbol", json!({ "target": "alpha" }), "signature"), ("refs", json!({ "target": "alpha" }), "beta"),
        ("refs", json!({ "target": "alpha", "mode": "calls" }), "beta"), ("deps", json!({ "target": "src/lib.rs" }), "["), ("analyze", json!({}), "layering"), ("analyze", json!({ "analysis": "complexity" }), "alpha"), ("analyze", json!({ "analysis": "complexity", "format": "svg" }), "<svg"),
        ("annotate", json!({ "action": "add", "target": "alpha", "kind": "note", "body": "hello" }), "fresh"), ("annotate", json!({ "action": "list", "target": "alpha" }), "hello")] {
        let (e, s) = m.tool(n, a.clone());
        assert!(!e && s.contains(want), "{n} {a}: {s}");
    }
    for (n, a, want) in [("search", json!({ "query": "$X + 1", "mode": "pattern", "language": "rust" }), "a + 1"), ("outline", json!({ "budget": 500 }), "alpha"), ("outline", json!({ "focus": "beta" }), "beta")] {
        let (e, s) = m.tool(n, a.clone());
        assert!(!e && s.contains(want), "{n} {a}: {s}");
    }
    // A review needs history, and says so.
    let (e, s) = m.tool("review", json!({}));
    assert!(e && s.contains("Git"), "{s}");
    let (e, s) = m.tool("symbol", json!({ "target": "nope" }));
    assert!(e && s.contains("not found"), "{s}");
    let (e, s) = m.tool("outline", json!({ "path": "src/lib.rs", "typo": 1 }));
    assert!(e && s.contains("typo"), "{s}");
    assert!(m.tool("read", json!({ "target": "../../../../etc/passwd" })).0);
    assert_eq!(m.rpc("tools/call", json!({ "name": "rm" }))["error"]["code"], -32602);
    assert_eq!(m.rpc("nope", json!({}))["error"]["code"], -32601);
    writeln!(m.i, "{{oops").unwrap();
    assert_eq!(m.line()["error"]["code"], -32700);
    // Edits show up without being announced.
    p.write(&[("src/new.rs", "pub fn brand_new() { alpha(1) }\n")]);
    assert!(!m.tool("symbol", json!({ "target": "brand_new" })).0);
}

/// Many agents, one index, files changing meanwhile, and its owner killed.
#[test]
fn processes_share_one_index() {
    let p = P::new(&[("src/lib.rs", LIB)]);
    let mut first = Mcp::new(&p);
    assert!(!first.tool("symbol", json!({ "target": "alpha" })).0);
    std::thread::scope(|s| {
        for w in 0..6 {
            let p = &p;
            s.spawn(move || {
                let mut m = Mcp::new(p);
                for i in 0..8 {
                    p.write(&[(&format!("src/w{w}.rs"), &format!("pub fn w{w}_{i}() {{ alpha(1) }}\n"))]);
                    let (e, t) = m.tool("symbol", json!({ "target": format!("w{w}_{i}") }));
                    assert!(!e, "writer {w} step {i}: {t}");
                    let (e, t) = m.tool("annotate", json!({ "action": "add", "target": ".", "kind": "note", "body": format!("{w}/{i}") }));
                    assert!(!e, "{t}");
                }
            });
        }
        std::thread::sleep(std::time::Duration::from_millis(400));
        // The first session owns the index; the others must take over.
        first.p.kill().unwrap();
    });
    let notes = p.json(&["-n", "1000", "annotations"]);
    let mut b = strs(&notes, "body");
    b.sort();
    b.dedup();
    // A note in flight when the owner died was sent again, and stored once.
    assert_eq!((b.len(), notes.as_array().unwrap().len()), (48, 48));
    assert_eq!(p.json(&["-n", "100", "symbols", "w?_7"]).as_array().unwrap().len(), 6);
}

#[test]
fn a_crash_while_indexing_heals() {
    let p = P::new(&[]);
    for i in 0..400 { p.write(&[(&format!("m{i}.ts"), &format!("import {{ f{j} }} from './m{j}'\nexport function f{i}() {{ return f{j}() }}\n", j = (i + 1) % 400))]); }
    for ms in [5, 20, 40, 60, 80, 100, 130, 160, 200, 260] {
        p.write(&[("m0.ts", &format!("import {{ f1 }} from './m1'\nexport function f0() {{ return f1({ms}) }}\n"))]);
        if ms % 40 == 0 { let _ = std::fs::remove_dir_all(p.root().join(".aperture/index")); }
        let mut c = p.cmd(&["index"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(ms));
        let _ = c.kill();
        let _ = c.wait();
        assert_eq!(p.json(&["-n", "1000", "symbols", "f*"]).as_array().unwrap().len(), 400, "killed after {ms} ms");
        assert_eq!(p.json(&["refs", "f1"])["total"], 2, "killed after {ms} ms");
    }
}

#[test]
fn a_damaged_index_is_rebuilt() {
    let p = P::new(&[("src/lib.rs", LIB)]);
    p.json(&["annotate", "--kind", "note", "alpha", "keep me"]);
    p.git(&["init", "-q"]);
    p.commit("one");
    p.json(&["backfill"]);
    let index = p.root().join(".aperture/index");
    let find = |d: &str| walk(&index.join(d));
    for d in ["sheet", "text", "metrics", "facts.redb"] {
        let files = find(d);
        assert!(!files.is_empty(), "{d}");
        for f in files { let n = std::fs::metadata(&f).unwrap().len(); std::fs::write(&f, vec![0xAB; n as usize / 2]).unwrap(); }
        assert_eq!(p.json(&["refs", "alpha"])["total"], 1, "after damaging {d}");
        assert_eq!(p.json(&["search", "keep me"]).as_array().unwrap().len(), 1, "after damaging {d}");
        let (c, _, e) = p.raw(&["analyze", "trend"]);
        assert!(c == 0 || e.contains("backfill"), "after damaging {d}: {c} {e}");
        p.json(&["backfill"]);
        assert_eq!(p.json(&["analyze", "trend"])["lines"][0]["points"].as_array().unwrap().len(), 1, "after damaging {d}");
    }
}
fn walk(p: &Path) -> Vec<std::path::PathBuf> {
    if p.is_file() { return vec![p.into()]; }
    std::fs::read_dir(p).into_iter().flatten().flat_map(|e| walk(&e.unwrap().path())).collect()
}

#[test]
fn stack_graphs_results_join_the_same_nodes() {
    let main = "import { mk } from './lib'\nmk().run()\n";
    let p = P::new(&[("lib.ts", "export class A { run() {} }\nexport class B { run() {} }\nexport function mk() { return new A() }\n"), ("main.ts", main)]);
    let blob = |f: &str| { let o = Command::new("git").args(["hash-object", "--no-filters"]).arg(p.root().join(f)).output().unwrap(); String::from_utf8(o.stdout).unwrap().trim().to_string() };
    let index = |b: &str| json!({ "tool": "t", "documents": [
        { "path": "lib.ts", "blob": blob("lib.ts"), "names": [[17, 20, true, "lib.ts:17"]] }, { "path": "main.ts", "blob": b, "names": [[32, 35, false, "lib.ts:17"]] }] }).to_string();
    let f = p.root().join("names.json");
    let import = |b: &str| { std::fs::write(&f, index(b)).unwrap(); p.json(&["import", "--view", "stack-graphs", f.to_str().unwrap()]) };
    assert_eq!(import("0000000000000000000000000000000000000000")["rejected"], 1, "resolved from other content");
    assert_eq!(import(&blob("main.ts"))["documents"], 2);
    // An index made in a part of the project says so, and fits there.
    std::fs::create_dir_all(p.root().join("part")).unwrap();
    std::fs::write(p.root().join("part/only.ts"), "export const x = 1\n").unwrap();
    std::fs::write(&f, json!({ "tool": "t", "documents": [{ "path": "only.ts", "blob": blob("part/only.ts"), "names": [[13, 14, true, "only.ts:13"]] }] }).to_string()).unwrap();
    let args = ["import", "--view", "stack-graphs", f.to_str().unwrap()];
    let (c, _, e) = p.raw(&args);
    assert!(c != 0 && e.contains("--prefix part"), "{e}");
    assert_eq!(p.json(&[&args[..], &["--prefix", "part"]].concat())["documents"], 1);
    let r = p.json(&["refs", "A.run"]);
    assert_eq!((r["total"].as_u64(), r["references"][0]["view"].as_str(), r["references"][0]["confidence"].as_str()), (Some(1), Some("stack-graphs"), Some("scoped")), "{r}");
}

#[test]
fn similar_code_is_found_whatever_its_names() {
    let f = |n: &str, a: &str, b: &str| format!("def {n}({a}):\n    {b} = []\n    for x in {a}:\n        if x > 10:\n            {b}.append(x * 2)\n    return {b}\n");
    let other = "def other(q):\n    while q:\n        q = q.next\n    raise ValueError(q)\n";
    let p = P::new(&[("a.py", &f("first", "xs", "out")), ("b.py", &f("second", "rows", "acc")), ("c.py", other)]);
    let hits = |args: &[&str]| p.json(args).to_string();
    let by_target = hits(&["similar", "--target", "first"]);
    assert!(by_target.contains("second") && !by_target.contains("other"), "{by_target}");
    let by_snippet = hits(&["similar", "-l", "python", "--snippet", &f("third", "zs", "r")]);
    assert!(by_snippet.contains("first") && by_snippet.contains("second") && !by_snippet.contains("other"), "{by_snippet}");
    // Of a line or two the names tell which place is meant, however short.
    let p = P::new(&[("a.py", "def one(key):\n    return isinstance(key, int)\n"), ("b.py", "def two(row):\n    return max(row, low)\n"), ("c.py", "def three(key, x):\n    if x and isinstance(key, int):\n        return 1\n")]);
    for s in ["isinstance(key, int)", "isinstance(key"] {
        let r = p.json(&["similar", "-l", "python", "--snippet", s]);
        let names: Vec<String> = r["data"]["items"].as_array().or(r["items"].as_array()).unwrap_or_else(|| panic!("{r}")).iter().map(|i| i["label"].as_str().unwrap().to_string()).collect();
        assert!(names.len() >= 2 && names[..2].iter().all(|n| n == "one" || n == "three"), "{s}: {names:?}");
    }
}

/// Needs a compiler: point APERTURE_TEST_TYPESCRIPT at a `typescript` package.
/// Run it once for each major version, as they have two different interfaces.
#[test]
fn typescript_answers_about_types() {
    let Some(ts) = std::env::var_os("APERTURE_TEST_TYPESCRIPT") else { eprintln!("skipped: APERTURE_TEST_TYPESCRIPT is not set"); return };
    let src = "// words\nexport interface S { k: 'a' | 'b'; n?: number }\nexport function area(s: S): number { return s.n ?? 0 }\nconst x: any = 1\nexport const leaked = x.foo\nexport const n: number = 'no'\ndeclare const s: S\n";
    let p = P::new(&[("a.ts", src), ("tsconfig.json", r#"{"compilerOptions":{"strict":true}}"#)]);
    std::fs::create_dir(p.root().join("node_modules")).unwrap();
    std::os::unix::fs::symlink(&ts, p.root().join("node_modules/typescript")).unwrap();
    let ask = |a: &[&str]| p.json(&[&["--trust", "lang", "typescript"], a].concat());
    let fails = |a: &[&str], why: &str| { let (c, _, e) = p.raw(&[&["--trust", "lang", "typescript"], a].concat()); assert!(c != 0 && e.contains(why), "{a:?}: {c} {e}") };
    let t = ask(&["type", "at=a.ts:7:15"]);
    assert_eq!((t["type"].as_str(), strs(&t["members"], "name")), (Some("S"), vec!["k".into(), "n".into()]), "{t}");
    assert_eq!(ask(&["type", "at=a.ts:3:17"])["signatures"][0]["returns"], "number");
    assert_eq!(strs(&ask(&["exports", "path=a.ts"])["exports"], "name").len(), 4);
    let d = ask(&["diagnostics", "path=a.ts"]);
    assert_eq!((d["diagnostics"].as_array().unwrap().len(), d["diagnostics"][0]["line"].as_u64(), d["diagnostics"][0]["code"].as_u64()), (1, Some(6), Some(2322)), "{d}");
    let any = ask(&["any", "path=a.ts"]);
    let names = strs(&any["any"], "name");
    assert!(names.contains(&"x".into()) && names.contains(&"leaked".into()) && !names.contains(&"S".into()) && !names.contains(&"area".into()), "{any}");
    p.write(&[("o.ts", "import { area } from './a'\nexport function f(a: string): 1\nexport function f(a: 'q'): 1\nexport function f(a: number, b: string): 2\nexport function f(a: number): 2\nexport function f(a: any, b?: any): any { return a }\nexport class C {\n  m(x: string): void\n  m(x: number): void\n  m(x: any) { f(x); f('s') }\n}\nexport function one(x: number) { return area({ k: 'a' }) }\n"),
        ("deep.ts", "type D<T, N extends number, A extends unknown[] = []> = A['length'] extends N ? T : D<T | A['length'], N, [...A, 1]>\nexport const deep: D<never, 400> = 3\n")]);
    let o = ask(&["overloads", "path=o.ts"]);
    assert_eq!((strs(&o["overloaded"], "name"), o["overloaded"][0]["overloads"].as_array().unwrap().len(), &o["overloaded"][0]["line"]), (vec!["f".to_string(), "m".into()], 4, &json!(2)), "{o}");
    let problems: Vec<(String, u64)> = o["overloaded"][0]["problems"].as_array().unwrap().iter().map(|x| (x["problem"].as_str().unwrap().to_string(), x["overload"].as_u64().unwrap())).collect();
    if o["note"].is_null() { assert_eq!(problems[0], ("unreachable".into(), 2), "{o}"); }
    assert!(problems.iter().any(|x| x.0.contains("optional") && x.1 == 4), "{o}");
    assert!(o["overloaded"][1]["problems"][0]["problem"].as_str().unwrap().contains("union"), "{o}");
    let c = ask(&["cost"]);
    assert!(c["totals"]["types"].as_u64().unwrap() > 1000 && c["files"]["rows"].as_array().unwrap().iter().any(|f| f["path"] == "deep.ts"), "{c}");
    assert_eq!((&c["slow_code"]["rows"][0]["path"], &c["slow_code"]["rows"][0]["line"]), (&json!("deep.ts"), &json!(2)), "{c}");
    fails(&["type", "at=a.ts:1:5"], "nothing here has a type");
    fails(&["any"], "needs `path`");
    // A folder, of which one part is described by a configuration that only
    // the nearest one names.
    p.write(&[("web/tsconfig.json", r#"{"files":[],"references":[{"path":"./tsconfig.app.json"}]}"#), ("web/tsconfig.app.json", r#"{"compilerOptions":{"strict":true,"composite":true,"target":"es2022","module":"esnext"},"include":["src"]}"#),
        ("web/src/w.ts", "export function len(s: string | undefined) { return s.length }\nexport const w = JSON.parse('1')\n"),
        ("web/src/f.ts", "async function go() {}\ngo()\nvoid go()\nawait go()\ngo().catch(() => {})\ngo().catch(1 as any)\ngo().finally(() => {})\n1 > 2 ? go() : 1;\n[1].map(go)\nlet x = go()\nx = go()\nconst pair: [number, string] = [1, 'a']\npair\nexport {}\n")]);
    let d = ask(&["diagnostics", "web"]);
    assert!(d["diagnostics"].as_array().unwrap().iter().any(|d| d["path"] == "web/src/w.ts" && d["message"].as_str().unwrap().contains("undefined")), "strict is said by the second configuration: {d}");
    let a = ask(&["any", ".", "limit=1"]);
    assert_eq!((a["any"].as_array().unwrap().len(), &a["skipped"]), (1, &Value::Null), "{a}");
    assert!(strs(&a["by_file"], "path").contains(&"web/src/w.ts".to_string()) && a["omitted"].as_u64().unwrap() > 1, "{a}");
    let lines = |v: &Value| v.as_array().unwrap().iter().map(|f| f["line"].as_u64().unwrap()).collect::<Vec<_>>();
    assert_eq!(lines(&ask(&["floating", "web/**/*.ts"])["floating"]), [2, 6, 7, 8, 9]);
    let r = p.json(&["--trust", "analyze", "floating-promises", "web"]);
    assert_eq!((r["items"].as_array().unwrap().len(), &r["items"][0]["at"]["path"]), (5, &json!("web/src/f.ts")), "{r}");
    fails(&["exports", "web"], "is a directory");
    let (c, _, e) = p.raw(&["analyze", "floating-promises"]);
    assert!(c != 0 && e.contains("aperture trust"), "{e}");
    fails(&["type", "at=../x.ts:1:1"], "../x.ts");
    assert_ne!(p.raw(&["lang", "typescript", "any", "path=a.ts"]).0, 0, "ran an untrusted compiler");
}

/// The same for a plugin, down to what code in an object, a constructor and a
/// function in a wrapper reach, and how far away a test may be.
#[test]
fn a_plugin_can_do_what_untested_changes_does() {
    let chain: String = (1..10).map(|n| format!("export function f{n}() {{ return f{}(); }}\n", n + 1)).collect();
    let p = P::new(&[("aperture.toml", "[[plugin]]\nname='cwt'\ncommand=['python3','p.py']\n"), ("p.py", include_str!("../../../examples/plugins/untested_changes.py")), ("a.ts", "export {};\n"), ("a.test.ts", "export {};\n")]);
    p.git(&["init", "-q"]);
    p.commit("one");
    p.write(&[
        ("a.ts", &format!("{chain}export function f10() {{}}\nfunction inObject() {{ return 1; }}\nexport function sheet() {{ return {{ columns: [1].map(() => inObject()) }}; }}\nexport class Box {{\n  constructor() {{ made(); }}\n}}\nfunction made() {{}}\nfunction deep() {{}}\nexport const Button = forwardRef(function Button() {{ deep(); }});\nexport function alone() {{}}\n")),
        ("a.test.ts", "import { f1, sheet, Box, Button } from './a';\nf1(); sheet(); new Box(); Button();\n")]);
    let names = |id: &str| { let (c, o, e) = p.raw(&["--trust", "--bare", "analyze", id]); assert_eq!(c, 0, "{e}"); strs(&serde_json::from_str::<Value>(&o).unwrap()["items"], "message") };
    assert_eq!(names("untested-changes"), ["alone was added and no test is seen to reach it"]);
    assert_eq!(names("changed-without-test"), names("untested-changes"));
}

/// What our own report can say, a rule of a project can say as well.
#[test]
fn a_rule_can_do_what_unused_does() {
    let p = P::new(&[
        ("aperture.toml", "check_files = ['dead-code.toml']\n"), ("dead-code.toml", include_str!("../../../examples/checks/dead-code.toml")),
        ("a.ts", "function lonely() { return 1; }\nfunction used() { return 2; }\nfunction maybe() {}\nconst kept = used();\nconsole.log(kept);\ninterface Shape { x: number }\nclass Cart { total() { return 1; } }\nnew Cart();\n"),
        ("b.ts", "import * as far from './not-there';\nfar.maybe();\nfunction again(): void { again(); }\n"),
        ("gen.ts", "// @generated\nfunction made() {}\n"),
        ("m.py", "def _alone():\n    return 1\ndef _called():\n    return 2\n_called()\nif __name__ == '__main__':\n    pass\n"),
        ("go.mod", "module x.y/z\n"), ("a.go", "package z\nconst lone = 1\nfunc init() {}\nfunc idle() {}\ntype t struct{}\nfunc (t) M() {}\n"),
        ("Cargo.toml", "[package]\nname = 'r'\nversion = '0.1.0'\n"), ("src/lib.rs", "struct Idle;\nfn idle() {}\nfn busy() {}\npub fn api() { busy() }\n"),
    ]);
    let places = |id: &str, sure: bool| -> Vec<String> {
        let r = p.json(&["analyze", id]);
        let mut v: Vec<String> = r["items"].as_array().unwrap().iter().filter(|i| !sure || i["guessed"] != true).map(|i| format!("{}:{}", i["at"]["path"].as_str().unwrap(), i["at"]["line"])).collect();
        v.sort();
        v
    };
    let ours = places("unused", false);
    assert_eq!(ours, places("dead-code", true));
    assert!(ours.contains(&"a.ts:1".into()) && ours.contains(&"src/lib.rs:2".into()) && !ours.contains(&"a.ts:3".into()) && !ours.contains(&"gen.ts:2".into()), "{ours:?}");
}

/// Only a function whose callers are all known is judged.
#[test]
fn a_parameter_that_never_varies() {
    let p = P::new(&[
        ("a.ts", "function g(a: string, opts?: number) { return a + opts; }\ng('x'); g('y');\n\
            const h = (a: number, deep: boolean): number => deep ? h(a - 1, deep) : a;\nh(1, true); h(2, true);\n\
            class D { constructor(a: number) {} }\nclass E extends D { constructor() { super(1); } }\nnew D(2); new D(2);\n\
            function spread(a: number, b: number) { return b; }\nspread(...[1, 2]); spread(1, 2);\n\
            function handed(a: number) { return a; }\nhanded(1); handed(1); [2].map(handed);\n"),
        ("m.py", "class A:\n    def go(self, x, y=1):\n        return x\n    def run(self):\n        self.go(1, 2)\n        A.go(self, 1, y=2)\n"),
        ("Cargo.toml", "[package]\nname = 'r'\nversion = '0.1.0'\n"),
        ("src/lib.rs", "use std::sync::Arc;\nstruct S;\nimpl S {\n    fn m(self: &Arc<Self>, n: u32, k: u32) -> u32 { n + k }\n}\nfn f(s: Arc<S>) { s.m(1, 2); S::m(&s, 3, 2); }\nfn n(a: u32, b: u32) -> u32 { a + b }\nfn e(a: u32) { n(a, 2); assert_eq!(n(4, 2), 6); }\nfn outer(what: u32) -> u32 { extern \"C\" { fn there(a: u32) -> u32; } unsafe { there(1) + there(1) + what } }\n"),
    ]);
    let r = p.json(&["analyze", "constant-parameters", "exported=true"]);
    let mut said: Vec<String> = strs(&r["items"], "message");
    said.sort();
    assert_eq!(said, ["A.go `x` is always `1` (2 calls)", "A.go `y` is always `2` (2 calls)", "S.m `k` is always `2` (2 calls)", "g nobody gives `opts` (2 calls)", "h `deep` is always `true` (2 calls)", "n `b` is always `2` (2 calls)"], "{r}");
}

/// A new project is indexed when someone says so: a command that is waited for
/// says at once what it lacks. After that the index follows the edits.
#[test]
fn a_new_project_is_indexed_when_asked_to() {
    let p = P::new(&[("a.ts", "export function a() { return 1 }\n")]);
    p.git(&["init", "-q", "-b", "main"]);
    p.commit("one");
    let run = |args: &[&str]| { let o = Command::new(env!("CARGO_BIN_EXE_aperture")).arg("-C").arg(p.root()).args(args).env("XDG_CONFIG_HOME", p.root().join(".aperture/cfg")).stdin(Stdio::null()).output().unwrap(); (o.status.code().unwrap(), String::from_utf8(o.stdout).unwrap(), String::from_utf8(o.stderr).unwrap()) };
    let q = ["ask", "find functions f show f.name, f.changes"];
    for c in [&q[..], &["callers", "a"], &["review"], &["status"]] { let (c, o, e) = run(c); assert!(c != 0 && o.is_empty() && e.contains("no index yet") && e.contains("aperture index") && e.contains("--auto-index"), "{o}{e}"); }
    // What can be asked is known without one.
    for c in [&["analyze"][..], &["analyze", "cycles", "--help"], &["analyze", "dead code"], &["limits"], &["ask"]] { let r = run(c); assert!(r.0 == 0, "{r:?}"); }
    let (c, o, e) = run(&["index"]);
    // Only the answer is on standard output, for whoever reads it with a program.
    assert!(c == 0 && serde_json::from_str::<Value>(&o).unwrap()["data"]["files"] == 1 && e.contains("goes on from there"), "{o}{e}");
    assert!(run(&q).1.contains("a  1"));
    p.write(&[("a.ts", "export function a() { return 2 }\nexport function b() { return 1 }\n")]);
    p.commit("two");
    let o = run(&q).1;
    assert!(o.contains("a  2") && o.contains("b  1"), "{o}");
    for (setting, flag) in [("auto_index = true\n", None), ("", Some("--auto-index")), ("", Some("--ephemeral"))] {
        let p = P::new(&[("a.ts", "export function a() {}\n"), ("aperture.toml", setting)]);
        let o = Command::new(env!("CARGO_BIN_EXE_aperture")).arg("-C").arg(p.root()).args(flag).args(["ask", "find functions f"]).env("XDG_CONFIG_HOME", p.root().join(".aperture/cfg")).stdin(Stdio::null()).output().unwrap();
        assert!(o.status.success(), "{setting}{flag:?}: {}", String::from_utf8_lossy(&o.stderr));
    }
}

/// The index may live outside the project, which then stays as it was. The
/// setting can change under a running server, and there is still one owner.
#[test]
fn the_index_may_be_kept_in_the_cache() {
    let p = P::new(&[("a.ts", "export function a() {}\n"), ("aperture.toml", "[store]\nindex = 'cache'\n")]);
    let cache = tempfile::tempdir().unwrap();
    let cmd = |args: &[&str]| { let mut c = Command::new(env!("CARGO_BIN_EXE_aperture")); c.arg("-C").arg(p.root()).arg("--auto-index").args(args).env("XDG_CACHE_HOME", cache.path()).env("XDG_CONFIG_HOME", cache.path()).stdin(Stdio::null()); c };
    let run = |args: &[&str]| { let o = cmd(args).output().unwrap(); (o.status.success(), String::from_utf8(o.stdout).unwrap(), String::from_utf8_lossy(&o.stderr).to_string()) };
    let names = || run(&["ask", "find functions f"]).1;
    assert!(names().contains("a.ts"));
    assert!(!p.root().join(".aperture").exists(), "nothing is written into the project");
    let status: Value = serde_json::from_str(&run(&["--bare", "status"]).1).unwrap();
    let dir = std::path::PathBuf::from(status["index"].as_str().unwrap());
    assert!(dir.starts_with(cache.path().canonicalize().unwrap()) || dir.starts_with(cache.path()), "{status}");
    assert!(dir.join("lock").exists(), "{status}");
    // A server follows edits and the setting itself.
    let mut server = cmd(&["serve"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    for (toml, inside) in [("[store]\nindex = 'cache'\n", false), ("", true), ("[store]\nindex = 'cache'\n", false)] {
        p.write(&[("aperture.toml", toml), ("b.ts", &format!("export function b{}() {{}}\n", toml.len()))]);
        std::thread::scope(|s| for _ in 0..4 { s.spawn(|| { let n = names(); assert!(n.contains(&format!("b{} b.ts", toml.len())), "{n}"); }); });
        let status: Value = serde_json::from_str(&run(&["--bare", "status"]).1).unwrap();
        assert_eq!(status["index"].as_str().unwrap().contains(".aperture/index"), inside, "{status}");
    }
    let _ = (server.kill(), server.wait());
    p.write(&[("aperture.toml", "[store]\nindex = '/tmp/x'\n")]);
    let (ok, _, e) = run(&["status"]);
    assert!(!ok && e.contains("`project` or `cache`"), "{e}");
}

/// A plugin that takes long stands for all long work: it ends when nobody
/// waits for it any more, and later requests are answered as ever.
#[test]
fn work_that_nobody_waits_for_ends() {
    let slow = "import json, os, sys, time\nr = json.load(sys.stdin)\nif r['op'] == 'manifest':\n    json.dump({'manifest': {'id': 'slow', 'question': '?'}}, sys.stdout)\nelse:\n    open('.aperture/pid', 'w').write(str(os.getpid()))\n    time.sleep(60)\n";
    let p = P::new(&[("a.ts", "export const a = 1\n"), ("slow.py", slow), ("aperture.toml", "[[plugin]]\nname='slow'\ncommand=['python3','slow.py']\n")]);
    assert_eq!(p.raw(&["trust"]).0, 0);
    let pid = p.root().join(".aperture/pid");
    let wait = |what: &str, ok: &dyn Fn() -> bool| { let t = std::time::Instant::now(); while !ok() { assert!(t.elapsed().as_secs() < 20, "{what}"); std::thread::sleep(std::time::Duration::from_millis(50)); } };
    let started = || std::fs::read_to_string(&pid).ok().filter(|s| !s.is_empty());
    let gone = |id: &str| !Command::new("kill").args(["-0", id]).stderr(Stdio::null()).status().unwrap().success();
    // An agent asks how far it is, then cancels.
    let mut m = Mcp::new(&p);
    writeln!(m.i, "{}", json!({ "jsonrpc": "2.0", "id": 50, "method": "tools/call", "params": { "name": "analyze", "arguments": { "analysis": "slow" }, "_meta": { "progressToken": "t" } } })).unwrap();
    let n = m.line();
    assert_eq!((&n["method"], &n["params"]["progressToken"]), (&json!("notifications/progress"), &json!("t")), "{n}");
    wait("the plugin starts", &|| started().is_some());
    // Others are answered meanwhile.
    writeln!(m.i, "{}", json!({ "jsonrpc": "2.0", "id": 51, "method": "tools/call", "params": { "name": "outline", "arguments": { "path": "a.ts" } } })).unwrap();
    loop { let r = m.line(); if r["id"] == 51 { assert!(r["result"]["isError"] != true, "{r}"); break; } assert_eq!(r["method"], "notifications/progress", "{r}"); }
    writeln!(m.i, "{}", json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 50 } })).unwrap();
    let id = started().unwrap();
    wait("the plugin ends", &|| gone(&id));
    std::fs::remove_file(&pid).unwrap();
    // Someone else's process asks the same server, and goes away.
    let mut c = p.cmd(&["analyze", "slow"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    wait("the plugin starts again", &|| started().is_some());
    c.kill().unwrap();
    c.wait().unwrap();
    let id = started().unwrap();
    wait("the plugin ends again", &|| gone(&id));
    m.n = 60;
    // Notes about the cancelled work may still be on their way.
    writeln!(m.i, "{}", json!({ "jsonrpc": "2.0", "id": 61, "method": "tools/call", "params": { "name": "outline", "arguments": { "path": "a.ts" } } })).unwrap();
    loop { let r = m.line(); assert_ne!(r["id"], 50, "who cancels expects no answer"); if r["id"] == 61 { assert!(r["result"]["isError"] != true, "{r}"); break; } }
}

#[test]
fn a_server_follows_its_configuration() {
    let p = P::new(&[("a.ts", "eval(1)\n"), ("b.ts", "import './a'\n")]);
    let mut m = Mcp::new(&p);
    let mut rules = |p: &P| (m.tool("analyze", json!({ "analysis": "rules" })), p.raw(&["analyze", "rules"]));
    let (first, other) = rules(&p);
    assert!(first.1.contains("has no [[rule]]") && other.0 == 2, "{first:?} {other:?}");
    // Both the server's own client and one that joins it see the new rule.
    let rule = "[[rule]]\nid = 'x'\nlanguage = 'typescript'\npattern = 'eval($_)'\nmessage = 'no eval'\n";
    p.write(&[("aperture.toml", rule)]);
    let (own, other) = rules(&p);
    assert!(own.1.contains("no eval") && other.1.contains("no eval"), "{own:?} {other:?}");
    // A mistake is named, and mending it is enough.
    p.write(&[("aperture.toml", "rule = 3")]);
    let (own, other) = rules(&p);
    assert!(own.0 && own.1.contains("aperture.toml") && other.0 != 0 && other.2.contains("aperture.toml"), "{own:?} {other:?}");
    p.write(&[("aperture.toml", &rule.replace("no eval", "never eval"))]);
    let (own, other) = rules(&p);
    assert!(own.1.contains("never eval") && other.1.contains("never eval"), "{own:?} {other:?}");
}

/// From flask's `routes_command`, which an agent wrote again as a method, with
/// small edits: too unlike as a whole, but most of its lines are the same.
#[test]
fn a_part_that_is_written_again_is_reported() {
    let same = "    rules = list(app.url_map.iter_rules())\n    ignored = set() if everything else {\"HEAD\", \"OPTIONS\"}\n    rows = []\n    for rule in rules:\n        row = [rule.endpoint, \", \".join(sorted((rule.methods or set()) - ignored))]\n        row.append(rule.rule)\n        rows.append(row)\n    widths = [max(len(row[i]) for row in rows) for i in range(3)]\n";
    let old = format!("def routes(app, everything):\n{same}    for row in rows:\n        print(widths, row)\n");
    let p = P::new(&[("cli.py", &old), ("app.py", "def other():\n    return 1\n")]);
    p.git(&["init", "-q", "-b", "main"]);
    p.git(&["add", "."]);
    p.git(&["-c", "user.name=a", "-c", "user.email=a@b", "commit", "-qm", "one"]);
    let copies = |p: &P| p.json(&["review", "HEAD", "--only", "new-copies"]);
    // Nothing to look at is not nothing found.
    assert!(copies(&p).to_string().contains("Nothing changed"));
    let new = format!("def other():\n    return 1\n\ndef text(app, everything, sort):\n    if not sort:\n        raise ValueError(sort)\n{same}    template = sort.join(str(w) for w in widths)\n    return [template.format(*row) for row in rows if row] or None\n");
    p.write(&[("app.py", &new)]);
    let r = copies(&p);
    let said: Vec<&str> = r["items"].as_array().unwrap().iter().map(|i| i["message"].as_str().unwrap()).collect();
    assert!(matches!(said[..], [m] if m.contains("text repeats a part of routes at cli.py:")), "{r}");
    // Moved, not copied.
    p.write(&[("cli.py", "def main():\n    return 2\n")]);
    assert_eq!(copies(&p)["items"].as_array().unwrap().len(), 0);
}

/// A change that is over is judged by the project of its time: later commits
/// moved the function and replaced the test.
#[test]
fn an_old_change_is_judged_in_its_version() {
    let p = P::new(&[("a.py", "def f():\n    return 1\n"), ("tests/test_old.py", "from a import f\ndef test_f():\n    assert f()\n")]);
    p.git(&["init", "-q", "-b", "main"]);
    let commit = |m: &str| { p.git(&["add", "-A"]); p.git(&["-c", "user.name=a", "-c", "user.email=a@b", "commit", "-qm", m]); };
    commit("one");
    p.write(&[("a.py", "def f():\n    return 2\n")]);
    commit("two");
    let args = ["review", "HEAD~1", "HEAD"];
    let then = p.json(&args);
    p.write(&[("a.py", "A = 1\nB = 2\nC = 3\n\ndef f():\n    return 2\n"), ("tests/test_new.py", "from a import f\ndef test_g():\n    assert f()\n")]);
    std::fs::remove_file(p.root().join("tests/test_old.py")).unwrap();
    // With edits that are not committed, and after they are.
    assert_eq!(p.json(&args), then);
    commit("three");
    let now = p.json(&["review", "HEAD~2", "HEAD~1"]);
    let said = now.to_string();
    assert!(said.contains("test_old.py") && !said.contains("test_new.py"), "{said}");
    assert_eq!(said.replace("HEAD~1", "HEAD").replace("HEAD~2", "HEAD~1"), then.to_string());
}

#[test]
fn what_would_keep_nothing_is_refused() {
    let p = P::new(&[("a.py", "x = 1\n")]);
    p.git(&["init", "-q", "-b", "main"]);
    p.git(&["add", "."]);
    p.git(&["-c", "user.name=a", "-c", "user.email=a@b", "commit", "-qm", "one"]);
    let (code, _, err) = p.raw(&["--ephemeral", "backfill"]);
    assert!(code != 0 && err.contains("keeps nothing"), "{err}");
}

#[test]
fn a_history_shows_commits_and_days() {
    let p = P::new(&[("a.py", "def f():\n    return 1\n")]);
    p.git(&["init", "-q", "-b", "main"]);
    p.git(&["add", "."]);
    p.git(&["-c", "user.name=a", "-c", "user.email=a@b", "commit", "-qm", "one"]);
    let id = p.json(&["log"]).as_array().unwrap()[0]["commit"]["id"].as_str().unwrap().to_string();
    let (_, out, err) = p.raw(&["-f", "text", "history", "a.py#f"]);
    assert!(out.contains(&id[..10]) && out.contains("20") && out.contains('-'), "{out}{err}");
}

#[test]
fn a_plugin_links_functions_to_files() {
    let toml = r#"
[[plugin]]
name = "writes"
command = ["python3", "outputs.py"]
[[relation]]
word = "produces"
analysis = "outputs"
from = "function"
to = "file"
source = "writer"
target = "output"
"#;
    let plugin = r#"
import json, sys
req = json.load(sys.stdin)
if req["op"] == "manifest":
    print(json.dumps({"manifest": {"id": "outputs", "question": "Which files are generated?", "reads": ["symbols"]}}))
else:
    writer = next(s["id"] for s in req["data"]["symbols"] if s["name"] == "generate")
    print(json.dumps({"report": {"title": "Generated", "shape": "table", "columns": ["output", "writer"], "rows": [["generated.py", writer]]}}))
"#;
    let p = P::new(&[("outputs.py", plugin), ("aperture.toml", toml), ("build.py", "def generate():\n    pass\n"), ("generated.py", "answer = 42\n")]);
    let q = "find functions f where f produces \"generated.py\" show f.name";
    let (c, o, e) = p.raw(&["--trust", "--bare", "-f", "json", "ask", q]);
    assert_eq!(c, 0, "{e}");
    assert_eq!(serde_json::from_str::<Value>(&o).unwrap()["rows"], serde_json::json!([["generate"]]));
    assert!(p.raw(&["ask"]).1.contains("produces"));
    let (c, _, e) = p.raw(&["--ephemeral", "--bare", "ask", q]);
    assert!(c != 0 && e.contains("is this project trusted?"), "{e}");
}

#[test]
fn trusted_predicates_are_discovered_and_bound_to_custom_entities() {
    let p = P::new(&[
        ("build.py", include_str!("../../../examples/plugins/build_targets.py")),
        ("aperture.toml", "[[plugin]]\nname='targets'\ncommand=['python3','build.py']\n"),
        ("a.py", "def f(): pass\n"),
        ("build-targets.json", r#"{"app":{"files":["a.py"],"owner":"web"},"other":{"files":[]}}"#),
    ]);
    let q = "find targets t, files f where t compiles f show t.name, t.maintainer, f.path";
    assert!(!p.raw(&["ask"]).1.contains("maintainer"));
    let (code, help, err) = p.raw(&["--trust","ask"]);
    assert!(code == 0 && help.contains("maintainer"), "{err} {help}");
    let (code, out, err) = p.raw(&["--trust","--bare","-f","json","ask",q]);
    assert_eq!(code,0,"{err}");
    assert_eq!(serde_json::from_str::<Value>(&out).unwrap()["rows"], serde_json::json!([["app","web","a.py"]]));
    p.write(&[("build-targets.json",r#"{"ghost":{"files":["missing.py"]}}"#)]);
    let (code,_,err)=p.raw(&["--trust","ask","find targets t show t.name"]);
    assert!(code != 0 && err.contains("missing.py"),"{err}");
    std::fs::remove_file(p.root().join("build-targets.json")).unwrap();
    let (code, _, err) = p.raw(&["--trust","--bare","ask","find files f where nothing compiles f"]);
    assert!(code != 0 && err.contains("incomplete"),"{err}");
}

#[test]
fn plugin_alias_validation_uses_only_available_manifests() {
    let config = "[[plugin]]\nname='targets'\ncommand=['python3','build.py']\n\
                  [[relation]]\nword='assembles'\npredicate='build.inputs'\n\
                  [[derive]]\nword='unbuilt'\nquery='find files f where nothing assembles f'\n";
    let p = P::new(&[
        ("build.py", include_str!("../../../examples/plugins/build_targets.py")),
        ("aperture.toml", config),
        ("a.py", "def f(): pass\n"),
    ]);
    p.git(&["init","-q"]);
    p.commit("base");
    let q = "find files f where f.parse_errors = 0 and f.path = \"a.py\" show f.path";
    assert_eq!(p.json(&["-f","json","ask",q])["rows"],json!([["a.py"]]));
    let old = q.replace("f where", "f at \"HEAD\" where");
    assert_eq!(p.json(&["--trust","-f","json","ask",&old])["rows"],json!([["a.py"]]));
    p.write(&[("aperture.toml",&config.replace("build.inputs","build.typo"))]);
    let (code,_,err)=p.raw(&["--trust","ask",q]);
    assert!(code != 0 && err.contains("build.typo"),"{err}");
}

#[test]
fn plugin_cannot_shadow_the_predicate_inspector() {
    let p=P::new(&[
        ("build.py",&include_str!("../../../examples/plugins/build_targets.py").replace("\"id\": \"build-targets\"","\"id\": \"predicates\"")),
        ("aperture.toml","[[plugin]]\nname='targets'\ncommand=['python3','build.py']\n"),
        ("a.py","def f(): pass\n"),
    ]);
    let r=p.json(&["--trust","-f","json","analyze","predicates"]);
    assert!(r["rows"].as_array().unwrap().iter().any(|row|row[0]=="syntax.parse_errors"),"{r}");
    assert!(!r.to_string().contains("build.inputs"));
}

#[test]
fn plugin_reuse_requires_trust_and_complete_declared_inputs() {
    let script=r#"
import sys, json, pathlib
r=json.load(sys.stdin)
if r["op"]=="manifest":
    m={"id":"metrics","question":"Test","predicates":[{"name":"test.score","word":"customscore","version":1,"key":["file"],"value":"integer"}]}
    if pathlib.Path("cache").exists():
        m["predicate_cache"]={"version":int(pathlib.Path("cache").read_text()),"files":["input"]}
    print(json.dumps({"manifest":m}))
else:
    with open("runs","a") as f: f.write("x")
    value=r["inputs"]["input"] if "inputs" in r else pathlib.Path("input").read_text()
    print(json.dumps({"batch":{"scope":"all","coverage":"partial" if value is None else "complete","rows":[{"key":["a.ts"],"certain":True,"value":int(value or 0)}]}}))
"#;
    let p=P::new(&[("p.py",script),("a.ts","export const a=1;\n"),("cache","1"),("input","2"),("aperture.toml","[[plugin]]\nname='metrics'\ncommand=['python3','p.py']\n")]);
    let q="derive selected = find files f where f.customscore > 1; find files f where f.selected and f.path = \"a.ts\" show f.path";
    let ask=||p.json(&["--trust","-f","json","ask",q])["rows"].clone();
    let count=||std::fs::read(p.root().join("runs")).unwrap().len();
    assert_eq!(ask(),json!([["a.ts"]]));
    assert_eq!(ask(),json!([["a.ts"]]));
    assert_eq!(count(),1);
    assert_ne!(p.raw(&["ask",q]).0,0);
    assert_eq!(count(),1);
    p.write(&[("input","1")]);
    assert_eq!(ask(),json!([]));
    assert_eq!(count(),2);
    p.write(&[("cache","2")]);
    assert_eq!(ask(),json!([]));
    assert_eq!(count(),3);
    std::fs::remove_file(p.root().join("input")).unwrap();
    for _ in 0..2 {
        let (code,_,err)=p.raw(&["--trust","ask",q]);
        assert!(code!=0 && err.contains("incomplete"),"{err}");
    }
    assert_eq!(count(),5);
    std::fs::remove_file(p.root().join("cache")).unwrap();
    p.write(&[("input","3")]);
    for _ in 0..2 {assert_eq!(ask(),json!([["a.ts"]]));}
    assert_eq!(count(),7);
}

#[test]
fn external_revision_is_probed_before_reuse_and_confirmed_on_miss() {
    let script=r#"
import sys,json,pathlib
p=pathlib.Path
r=json.load(sys.stdin)
if r["op"]=="manifest":
    print(json.dumps({"manifest":{"id":"metrics","question":"Test","predicate_cache":{"version":1,"revision":True},"predicates":[{"name":"test.score","word":"customscore","version":1,"key":["file"],"value":"integer"}]}}))
elif r["op"]=="predicate_revision":
    with open("probes","a") as f:f.write("x")
    print(json.dumps({"revision":p("version").read_text()}))
else:
    with open("runs","a") as f:f.write("x")
    v=r["revision"]
    print(json.dumps({"revision":"changed" if p("race").exists() else v,"batch":{"scope":"all","coverage":"complete","rows":[{"key":["a.ts"],"certain":True,"value":int(v)}]}}))
"#;
    let p=P::new(&[("p.py",script),("a.ts","export const a=1;\n"),("version","2"),("aperture.toml","[[plugin]]\nname='metrics'\ncommand=['python3','p.py']\n")]);
    let q="find files f where f.path = \"a.ts\" show f.customscore";
    let ask=||p.json(&["--trust","-f","json","ask",q])["rows"].clone();
    let count=|name|std::fs::read(p.root().join(name)).unwrap().len();
    for _ in 0..2 {assert_eq!(ask(),json!([["a.ts",2]]));}
    assert_ne!(p.raw(&["ask",q]).0,0);
    assert_eq!((count("probes"),count("runs")),(2,1));
    p.write(&[("version","3"),("race","x")]);
    for _ in 0..2 {
        let (code,_,err)=p.raw(&["--trust","ask",q]);
        assert!(code!=0 && err.contains("revision changed"),"{err}");
    }
    std::fs::remove_file(p.root().join("race")).unwrap();
    assert_eq!(ask(),json!([["a.ts",3]]));
    assert_eq!(ask(),json!([["a.ts",3]]));
    assert_eq!((count("probes"),count("runs")),(6,4));
    p.write(&[("version","")]);
    assert_ne!(p.raw(&["--trust","ask",q]).0,0);
    assert_eq!(count("runs"),4);
}

#[test]
fn restart_restores_joins_and_invalidates_hidden_bindings() {
    let p = P::new(&[
        ("a.ts", "export * from './b';\n"),
        ("b.ts", "export * from './c';\nexport const b = 1;\n"),
        ("c.ts", "export const c = 2;\n"),
    ]);
    let query = "derive trails = find files a, files b, files c where a reexports b and b reexports c and b.lines > 1 yield { source: a, target: c }; find trails t show t.source.path, t.target.path";
    let ask = || p.json(&["-f", "json", "ask", "--explain", query]);
    let first = ask();
    let second = ask();
    assert!(second.to_string().contains("0 owners visited, verified restart"), "{second}");
    assert_eq!(first["rows"], json!([["a.ts", "c.ts"]]), "{first}");
    assert_eq!(first["rows"], second["rows"]);
    p.write(&[("b.ts", "export * from './c';\n")]);
    assert_eq!(ask()["rows"], json!([]));
}
