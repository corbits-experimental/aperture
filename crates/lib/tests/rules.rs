//! Rules of a project, in both ways to write one, and what other tools report.

use aperture_lib::{Aperture, model::*, read_config};
use serde_json::{Value, json};

fn project(toml: &str) -> (tempfile::TempDir, Result<Aperture>) {
    let d = tempfile::tempdir().unwrap();
    let put = |p: &str, s: &str| { let p = d.path().join(p); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, s).unwrap(); };
    put("aperture.toml", toml);
    put("src/a.ts", "import { run } from \"./db\";\nexport function handler(req: any) {\n  const id = req.query.id;\n  return run(\"select \" + id);\n}\neval(\"1\");\n");
    put("src/db.ts", "const db = open();\nexport function run(sql: string) { return db.query(sql); }\n");
    put("lint.sarif", r#"{"runs":[{"tool":{"driver":{"name":"ESLint"}},"results":[{"ruleId":"no-eval","message":{"text":"eval is evil"},"locations":[{"physicalLocation":{"artifactLocation":{"uri":"file:///x/src/a.ts"},"region":{"startLine":6}}}]}]}]}"#);
    let a = read_config(d.path()).and_then(|c| Aperture::with(d.path(), c, aperture_lib::modules(), aperture_lib::memory_stores(d.path()))).and_then(|a| { a.refresh()?; Ok(a) });
    (d, a)
}
fn run(a: &Aperture, id: &str) -> Result<Report> { a.analyze(id, json!({}).as_object().unwrap()) }
fn items(r: Report) -> Vec<Finding> { let Shape::Findings { items } = r.shape else { panic!() }; items }

#[test]
fn rules_find_code_and_answers() {
    let (_d, a) = project(r#"
[[rule]]
id = "no-eval"
language = "typescript"
pattern = "eval($$$)"
message = "no eval"
[[rule]]
id = "sql"
query = "find data path from `req.query` to `db.query($$$)` avoiding `escape($$$)`"
message = "a request gets into a query"
severity = "error"
[[rule]]
id = "unused"
query = "find functions f where f.exported and nothing uses f"
message = "nobody uses $f"
severity = "note"
"#);
    let a = a.unwrap();
    let r = run(&a, "rules").unwrap();
    let v = items(r.clone());
    assert_eq!(v.iter().map(|f| (f.rule.as_str(), f.message.as_str(), f.at.path.as_str(), f.at.line)).collect::<Vec<_>>(), [("sql", "a request gets into a query", "src/db.ts", 2), ("no-eval", "no eval", "src/a.ts", 6), ("unused", "nobody uses handler", "src/a.ts", 2)]);
    let trail: Vec<String> = v[0].trail.iter().map(|s| format!("{} {}:{}", s.says, s.at.path, s.at.line)).collect();
    assert_eq!((trail.first().unwrap().as_str(), trail.last().unwrap().as_str()), ("req.query src/a.ts:3", "sql src/db.ts:2"));

    let s: Value = serde_json::from_str(&a.render(&r, "sarif").unwrap()).unwrap();
    let (run, first) = (&s["runs"][0], &s["runs"][0]["results"][0]);
    assert_eq!(run["tool"]["driver"]["rules"][first["ruleIndex"].as_u64().unwrap() as usize]["id"], first["ruleId"]);
    assert_eq!(first["codeFlows"][0]["threadFlows"][0]["locations"].as_array().unwrap().len(), trail.len());
    assert_eq!(first["partialFingerprints"]["primaryLocationLineHash"], v[0].fingerprint.as_str());
    // What is written can be read again.
    let again = aperture_lib::read_sarif(&s.to_string(), &Default::default()).unwrap();
    assert_eq!(again.iter().map(|f| (&f.at, &f.trail, &f.message, f.severity)).collect::<Vec<_>>(), v.iter().map(|f| (&f.at, &f.trail, &f.message, f.severity)).collect::<Vec<_>>());
}
#[test]
fn a_rule_written_wrong_says_so() {
    for (rule, says) in [
        ("query = \"find x\"", "rule r: "), ("", "or a `query`"), ("query = \"find functions f\"\npattern = \"x\"", "not both"), ("pattern = \"x\"", "which `language`"),
        ("query = \"find functions f\"\nlanguage = \"go\"", "belong to a `pattern`"), ("query = \"find functions f group by f.file\"", "group by"), ("query = \"find functions f\"\nseverity = \"bad\"", "severity `bad`"),
    ] {
        let (_d, a) = project(&format!("[[rule]]\nid = \"r\"\nmessage = \"m\"\n{rule}\n"));
        let e = run(&a.unwrap(), "rules").map_or_else(|e| e.to_string(), |r| items(r).into_iter().map(|f| f.message).collect());
        assert!(e.contains(says), "{rule}: {e}");
    }
}
#[test]
fn reports_of_other_tools_take_part() {
    let (_d, a) = project("reports = [\"lint.sarif\"]");
    let v = items(run(&a.unwrap(), "reported").unwrap());
    assert_eq!((v[0].rule.as_str(), v[0].at.path.as_str(), v[0].at.line), ("eslint/no-eval", "src/a.ts", 6));
    // A report that is not there is no clean bill.
    let (_d, a) = project("reports = [\"gone.sarif\"]");
    assert!(run(&a.unwrap(), "reported").unwrap_err().to_string().contains("run the tool"));
}

#[test]
fn doctor_names_what_is_not_understood() {
    let (d, a) = project("");
    let a = a.unwrap();
    assert!(items(run(&a, "doctor").unwrap()).is_empty());
    std::fs::write(d.path().join("src/c.ts"), "import { x } from './gone';\nimport { readFile } from 'fs';\nx(readFile);\n").unwrap();
    std::fs::write(d.path().join("src/d.ts"), "function broken( { return }}\n").unwrap();
    a.refresh().unwrap();
    let r = run(&a, "doctor").unwrap();
    assert!(r.notes.iter().any(|n| n.starts_with("typescript: ")), "{:?}", r.notes);
    assert_eq!(items(r).iter().map(|f| (f.rule.as_str(), f.at.path.as_str(), f.at.line)).collect::<Vec<_>>(), [("import-to-nowhere", "src/c.ts", 1), ("syntax-error", "src/d.ts", 1)]);
}
