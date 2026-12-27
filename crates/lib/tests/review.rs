//! What a change means, on a small project whose answers are known by hand.
mod common;
use aperture_lib::Aperture;
use aperture_lib::model::*;
use common::*;
use serde_json::{Value, json};
use std::path::Path;

fn run(a: &Aperture, id: &str, p: Value) -> Report { a.analyze(id, p.as_object().unwrap()).unwrap_or_else(|e| panic!("{id}: {e}")) }
fn sections(r: Report) -> Vec<Report> { match r.shape { Shape::Sections { sections } => sections, s => panic!("{s:?}") } }
fn part(r: &[Report], t: &str) -> Report { r.iter().find(|r| r.title.starts_with(t)).unwrap_or_else(|| panic!("no `{t}` in {:?}", r.iter().map(|r| &r.title).collect::<Vec<_>>())).clone() }
fn names(r: &Report) -> Vec<String> { match &r.shape { Shape::Ranking { items, .. } => items.iter().map(|i| i.label.clone()).collect(), s => panic!("{s:?}") } }
fn findings(r: &Report) -> Vec<(String, String)> { match &r.shape { Shape::Findings { items } => items.iter().map(|i| (i.rule.clone(), i.at.path.clone())).collect(), s => panic!("{s:?}") } }
fn rows(r: &Report) -> Vec<Vec<Value>> { match &r.shape { Shape::Table { rows, .. } => rows.clone(), s => panic!("{s:?}") } }

const CORE: &str = "export function add(a: number, b: number) {\n  return a + b;\n}\nexport function sub(a: number, b: number) {\n  return a - b;\n}\n";
fn start(root: &Path) {
    write(root, &[
        ("src/core.ts", CORE),
        ("src/mid.ts", "import { add } from './core';\nexport function twice(n: number) {\n  return add(n, n);\n}\n"),
        ("src/app.ts", "import { twice } from './mid';\nexport function main() {\n  return twice(2);\n}\n"),
        ("src/other.ts", "import { sub } from './core';\nexport function minus(n: number) {\n  return sub(0, n);\n}\n"),
        ("src/schema.ts", "export const version = 0;\n"),
        ("test/mid.test.ts", "import { twice } from '../src/mid';\nfunction testTwice() {\n  if (twice(2) !== 4) throw 1;\n}\ntestTwice();\n"),
        ("package.json", "{\"name\":\"p\",\"exports\":{\"./core\":\"./src/core.ts\",\"./other\":\"./src/other.ts\"}}"),
        ("aperture.toml", "[[rule]]\nid = \"no-console\"\nlanguage = \"typescript\"\npattern = \"console.log($$$)\"\nmessage = \"use the logger\"\nseverity = \"error\"\nexcept = [\"scripts/**\"]\n"),
    ]);
    git(root, &["init", "-q"]);
    commit(root, "start");
    // core and schema always change together.
    for i in 1..=6 {
        write(root, &[("src/core.ts", &format!("{CORE}export const build = {i};\n")), ("src/schema.ts", &format!("export const version = {i};\n"))]);
        commit(root, &format!("step {i}"));
    }
}

#[test]
fn review_of_uncommitted_work() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    start(root);
    write(root, &[
        ("src/core.ts", &format!("{}export const build = 6;\n", CORE.replace("add(a: number, b: number)", "add(a: number, b: number, c: number)").replace("a + b", "a + b + c"))),
        ("src/fresh.ts", "export function report(x: number) {\n  console.log(x);\n}\n"),
        ("scripts/log.ts", "console.log(1);\n"),
        // What a test reads is no test.
        ("test/fixtures/user.ejs", "<p><%= name %></p>\n"),
    ]);
    let a = open(root);
    let r = sections(run(&a, "review", json!({})));
    // Files Git has not seen yet are part of it.
    let sym: Vec<(String, String)> = rows(&part(&r, "Changed symbols")).iter().map(|r| (r[0].as_str().unwrap().into(), r[2].as_str().unwrap().into())).collect();
    assert_eq!(sym, [("signature".to_string(), "add".to_string()), ("added".into(), "report".into())]);
    let api = part(&r, "Changes to what others");
    assert_eq!(findings(&api), [("api-signature".to_string(), "src/core.ts".to_string())]);
    let Shape::Findings { items } = &api.shape else { panic!() };
    assert!(items[0].severity == Severity::Error && items[0].message.contains("in 1 files") && items[0].message.contains("src/mid.ts"), "{}", items[0].message);
    // The rule also hits scripts/, which it exempts.
    assert_eq!(findings(&part(&r, "Problems")), [("no-console".to_string(), "src/fresh.ts".to_string())]);
    assert_eq!(names(&part(&r, "Other files this reaches")), ["src/mid.ts", "src/app.ts"]);
    assert_eq!(names(&part(&r, "Tests to run")), ["test/mid.test.ts"]);
    let untested = part(&r, "Changed without a test");
    assert_eq!(findings(&untested), [("untested-change".to_string(), "src/fresh.ts".to_string())]);
    assert_eq!(names(&part(&r, "Usually changed together")), ["src/schema.ts"]);
    assert_eq!(names(&run(&a, "affected-tests", json!({}))), ["test/mid.test.ts"]);
    assert_eq!(findings(&run(&a, "api-changes", json!({}))).len(), 1);
    // `sub` is used but no test gets there; `add` is reached through `twice`.
    let u = names(&run(&a, "untested", json!({})));
    assert!(u.contains(&"sub".into()) && u.contains(&"minus".into()) && !u.contains(&"add".into()), "{u:?}");
    for f in ["text", "markdown", "csv", "json", "sarif"] { assert!(!a.render(&run(&a, "review", json!({})), f).unwrap().is_empty()); }
}

#[test]
fn review_of_commits_and_branches() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    start(root);
    git(root, &["checkout", "-q", "-b", "work"]);
    write(root, &[("src/core.ts", &format!("{}export const build = 6;\n", CORE.replace("sub", "minus2"))), ("src/other.ts", "export const gone = 1;\n")]);
    commit(root, "rename sub");
    git(root, &["checkout", "-q", "main"]);
    write(root, &[("src/app.ts", "export function main() {}\n")]);
    commit(root, "elsewhere");
    git(root, &["checkout", "-q", "work"]);
    let a = open(root);
    // What main did meanwhile is not part of the change.
    let paths = |r: &Report| findings(r).into_iter().collect::<std::collections::BTreeSet<_>>();
    let want = [("api-removed".to_string(), "src/other.ts".to_string()), ("api-renamed".into(), "src/core.ts".into())].into();
    assert_eq!(paths(&run(&a, "api-changes", json!({ "from": "main" }))), want);
    assert_eq!(paths(&run(&a, "api-changes", json!({ "to": "HEAD" }))), want);
    // Nothing uncommitted: the last commit.
    let r = run(&a, "review", json!({}));
    assert_eq!(r.title, "Review of the last commit");
    assert!(sections(run(&a, "review", json!({ "from": "HEAD" }))).is_empty());
    assert!(a.analyze("review", json!({ "from": "--output=x" }).as_object().unwrap()).is_err());
    // A project without history, and one with a single commit.
    let e = tempfile::tempdir().unwrap();
    write(e.path(), &[("a.ts", "export const a = 1;\n")]);
    assert!(open(e.path()).analyze("review", &Default::default()).is_err());
    git(e.path(), &["init", "-q"]);
    commit(e.path(), "one");
    assert!(sections(run(&open(e.path()), "review", json!({}))).is_empty());
}

#[test]
fn bugs_are_traced_to_the_commit_that_made_them() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let v = |line: &str| format!("export function f(x: number) {{\n  // notes\n{line}\n  return x;\n}}\n");
    git(root, &["init", "-q"]);
    write(root, &[("a.ts", &v("  x = x + 1;")), ("b.ts", "export const b = 1;\n")]);
    commit(root, "start");
    write(root, &[("a.ts", &v("  x = x / 0;"))]);
    commit(root, "speed up");
    write(root, &[("b.ts", "export const b = 2;\n")]);
    commit(root, "unrelated");
    write(root, &[("a.ts", &v("  x = x / 2;").replace("notes", "other notes"))]);
    commit(root, "fix crash in f");
    let a = open(root);
    let s = sections(run(&a, "bug-origins", json!({})));
    assert_eq!(names(&s[0]), ["a.ts"]);
    // The comment came from "start", but comments break nothing.
    let t = rows(&s[1]);
    assert_eq!(t.iter().map(|r| r[2].as_str().unwrap()).collect::<Vec<_>>(), ["speed up"]);
    let risk = run(&a, "risk", json!({}));
    assert_eq!(names(&risk)[0], "a.ts");
    let Shape::Ranking { items, .. } = &risk.shape else { panic!() };
    // 1+1 and then 2+2 lines changed, in a file of 5 lines; writing it first is no churn.
    assert_eq!((items[0].extra["relative_churn"].as_f64(), items[0].extra["fixes"].as_u64(), items[0].extra["changes"].as_u64()), (Some(1.2), Some(1), Some(3)));
    assert_eq!(names(&run(&a, "function-hotspots", json!({}))), ["f"]);
}

/// Work that arrives by merges: the history lists only those.
#[test]
fn merges_stand_for_what_they_brought() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let v = |line: &str| format!("export function f(x: number) {{\n{line}\n  return x;\n}}\n");
    git(root, &["init", "-q"]);
    write(root, &[("a.ts", &v("  x = x + 1;"))]);
    commit(root, "start");
    let merge = |branch: &str, line: &str, title: &str| {
        git(root, &["checkout", "-q", "-b", branch]);
        write(root, &[("a.ts", &v(line))]);
        git(root, &["-c", "user.name=Ben", "commit", "-qam", "wip"]);
        git(root, &["checkout", "-q", "main"]);
        git(root, &["merge", "-q", "--no-ff", branch, "-m", &format!("Merge pull request #7 from x/{branch}\n\n{title}")]);
    };
    merge("speed", "  x = x / 0;", "Speed up f");
    merge("later", "  x = x / 2;", "Fix a crash in f");
    let a = open(root);
    let log = a.stores().vcs.clone().unwrap().history("HEAD", 9).unwrap();
    assert_eq!(log.iter().map(|c| (c.commit.author.as_str(), c.commit.summary.as_str())).collect::<Vec<_>>(), [("Ben", "Fix a crash in f (#7)"), ("Ben", "Speed up f (#7)"), ("Ann", "start")]);
    let s = sections(run(&a, "bug-origins", json!({})));
    assert_eq!(rows(&s[1]).iter().map(|r| r[2].as_str().unwrap()).collect::<Vec<_>>(), ["Speed up f (#7)"]);
    // Asking about lines still names who wrote them, and where.
    let b = a.history().blame("a.ts").unwrap();
    assert!(b.authors.iter().any(|x| x.author == "Ben" && x.lines == 1), "{b:?}");
}

/// A bug inside a closure, a struct value or a long string is a bug in code.
#[test]
fn bugs_inside_callbacks_and_long_strings_are_traced() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let go = |x: &str, y: &str| format!("package p\n\nfunc F(v []int) {{\n\teach(v, func(i int) {{\n\t\tuse({x})\n\t}})\n\tsave(T{{\n\t\tA: {y},\n\t}})\n}}\n");
    let ts = |x: &str| format!("export const q = `\n  select a\n  from {x}\n`;\n");
    write(root, &[("go.mod", "module m\n"), ("p.go", &go("i", "1")), ("q.ts", &ts("t"))]);
    git(root, &["init", "-q"]);
    commit(root, "start");
    for (made, fixed, bad, good) in [("closure", "Fix closure", ("p.go", go("i / 0", "1")), ("p.go", go("i / 2", "1"))), ("value", "Fix value", ("p.go", go("i / 2", "g(0)")), ("p.go", go("i / 2", "g(1)"))), ("query", "Fix query", ("q.ts", ts("x")), ("q.ts", ts("y")))] {
        write(root, &[(bad.0, &bad.1)]);
        commit(root, made);
        write(root, &[(good.0, &good.1)]);
        commit(root, fixed);
    }
    let s = sections(run(&open(root), "bug-origins", json!({})));
    assert_eq!(rows(&s[1]).iter().map(|r| r[2].as_str().unwrap().to_string()).collect::<std::collections::BTreeSet<_>>(), ["closure", "value", "query"].map(String::from).into());
}

/// Both sides of a conflict are still code, and the conflict is reported.
#[test]
fn conflicts_do_not_hide_code() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(root, &[("a.rs", "pub fn a() -> u32 { 1 }\npub fn k() -> u32 { a() }\n")]);
    git(root, &["init", "-q"]);
    commit(root, "one");
    write(root, &[("a.rs", "<<<<<<< HEAD\npub fn a() -> u32 { 2 }\n=======\npub fn a() -> u32 { 3 }\npub fn b() {}\n>>>>>>> other\npub fn k() -> u32 { a() }\n")]);
    let r = sections(run(&open(root), "review", json!({})));
    let sym: Vec<String> = rows(&part(&r, "Changed symbols")).iter().map(|r| format!("{} {} {}", r[0], r[2], r[3])).collect();
    assert_eq!(sym.iter().map(|s| s.replace('"', "")).collect::<std::collections::BTreeSet<_>>(), ["added a a.rs:4", "added b a.rs:5", "modified a a.rs:2"].map(String::from).into());
    assert_eq!(findings(&part(&r, "Problems")), [("merge-conflict".to_string(), "a.rs".to_string())]);
}

/// Names that Git quotes, lines that look like headers, and binary files.
#[test]
fn hunks_match_the_files() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let odd = ["a b.txt", "tab\there.txt", "quo\"te.txt", "ünï.txt", "back\\slash.txt", "-dash.txt"];
    git(root, &["init", "-q"]);
    for p in odd { write(root, &[(p, "one\ntwo\n-- three\nfour\n")]); }
    std::fs::write(root.join("bin"), [0u8, 1, 2]).unwrap();
    commit(root, "a");
    for p in odd { write(root, &[(p, "one\n++ b/evil\n@@ -1 +1 @@\nfour\nfive\n")]); }
    std::fs::write(root.join("bin"), [0u8, 9]).unwrap();
    let a = open(root);
    let vcs = a.stores().vcs.clone().unwrap();
    let mut h = vcs.hunks("HEAD", None).unwrap();
    h.sort_by(|a, b| (&a.path, a.new).cmp(&(&b.path, b.new)));
    let mut want: Vec<_> = odd.iter().flat_map(|p| [(p.to_string(), (2, 2), (2, 2)), (p.to_string(), (4, 0), (5, 1))]).collect();
    want.sort();
    assert_eq!(h.into_iter().map(|h| (h.path, h.old, h.new)).collect::<Vec<_>>(), want);
    commit(root, "b");
    let l = vcs.line_history("HEAD", 10).unwrap();
    let mut top: Vec<_> = l[0].iter().map(|l| (l.path.as_str(), l.added, l.deleted)).collect();
    top.sort();
    let mut want: Vec<_> = odd.iter().map(|p| (*p, 3, 2)).chain([("bin", 0, 0)]).collect();
    want.sort();
    assert_eq!((l.len(), top), (2, want));
}

#[test]
fn structure_of_a_small_project() {
    // Two groups of three, one link between them, and one file in the wrong
    // directory.
    let file = |uses: &[&str]| { let mut s = String::new(); for u in uses { let n = u.rsplit('/').next().unwrap(); s += &format!("import {{ {n} }} from '{u}';\n"); } s };
    let f = |name: &str, uses: &[&str]| format!("{}export function {name}() {{ {} }}\n", file(uses), uses.iter().map(|u| format!("{}();", u.rsplit('/').next().unwrap())).collect::<String>());
    let (_d, a) = project(&[
        ("a/a1.ts", &f("a1", &["./a2", "./a3"])), ("a/a2.ts", &f("a2", &["./a3"])), ("a/a3.ts", &f("a3", &["../b/b1"])),
        ("b/b1.ts", &f("b1", &["./b2", "./b3"])), ("b/b2.ts", &f("b2", &["./b3"])), ("b/b3.ts", &f("b3", &[])),
        ("a/lost.ts", &f("lost", &["../b/b1", "../b/b2", "../b/b3"])),
    ]);
    let s = sections(run(&a, "communities", json!({})));
    assert_eq!(rows(&s[0]).iter().map(|r| r[0].as_u64().unwrap()).collect::<Vec<_>>(), [4, 3]);
    assert_eq!(names(&s[1]), ["a/lost.ts"]);
    let s = sections(run(&a, "architecture", json!({})));
    // Reached files, itself included: a1 6, a2 5, a3 4, b1 3, b2 2, b3 1, lost 4 = 25 of 49.
    let cost = rows(&s[0]).into_iter().find(|r| r[0] == "propagation cost").unwrap();
    assert_eq!(cost[1], "51.0%");
    assert_eq!(names(&s[1])[0], "b/b3.ts");
    assert_eq!(names(&run(&a, "bridges", json!({})))[0], "b/b1.ts");
    // A map stays inside its budget and starts near the focus.
    let size = |r: &Report| a.render(r, "text").unwrap().len();
    let Shape::Tree { root } = run(&a, "map", json!({ "focus": "a/lost.ts" })).shape else { panic!() };
    assert_eq!(root.children[0].label, "a/lost.ts");
    assert!(size(&run(&a, "map", json!({ "budget": 40 }))) < size(&run(&a, "map", json!({}))));
    assert!(a.analyze("map", json!({ "focus": "nothing" }).as_object().unwrap()).is_err());
}
