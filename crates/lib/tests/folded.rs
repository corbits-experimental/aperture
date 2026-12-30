//! Complexity that was only moved, and files that a new one usually brings along.
mod common;
use aperture_lib::Aperture;
use aperture_lib::model::*;
use common::*;
use serde_json::{Value, json};

fn run(a: &Aperture, id: &str, p: Value) -> Report { a.analyze(id, p.as_object().unwrap()).unwrap_or_else(|e| panic!("{id}: {e}")) }
/// Name, folded complexity, helpers inlined, and files besides its own.
fn folded(files: &[(&str, &str)]) -> Vec<(String, f64, u64, u64)> {
    let (_d, a) = project(files);
    let Shape::Ranking { items, .. } = run(&a, "complexity", json!({ "metric": "folded" })).shape else { panic!() };
    items.into_iter().map(|i| (i.label, i.value, i.extra["single_use_helpers"].as_u64().unwrap(), i.extra["other_files"].as_u64().unwrap())).collect()
}
fn row(n: &str, v: f64, helpers: u64, files: u64) -> (String, f64, u64, u64) { (n.into(), v, helpers, files) }
fn rows(r: Report) -> Vec<Vec<String>> { let Shape::Table { rows, .. } = r.shape else { panic!() }; rows.iter().map(|r| r.iter().map(|c| c.as_str().map_or(c.to_string(), String::from)).collect()).collect() }

const WHOLE: &str = "export function f(a: number[], b: boolean) {\n  for (const x of a) {\n    if (b) {\n      if (x > 1) {\n        while (x) { g(x); }\n      }\n    }\n  }\n}\n";
const OUTER: &str = "export function f(a: number[], b: boolean) {\n  for (const x of a) {\n    if (b) {\n      h(x);\n    }\n  }\n}\n";
const INNER: &str = "export function h(x: number) {\n  if (x > 1) {\n    while (x) { g(x); }\n  }\n}\n";

#[test]
fn extraction_leaves_folded_complexity_as_it_was() {
    // 1 + 2 + 3 + 4, in one piece, in two, and in two files.
    assert_eq!(folded(&[("a.ts", WHOLE)]), [row("f", 10.0, 0, 0)]);
    assert_eq!(folded(&[("a.ts", &format!("{OUTER}{INNER}"))]), [row("f", 10.0, 1, 0)]);
    assert_eq!(folded(&[("a.ts", &format!("import {{ h }} from './b';\n{OUTER}")), ("b.ts", INNER)]), [row("f", 10.0, 1, 1)]);
    // The same in the other languages, each through two extractions.
    assert_eq!(folded(&[("a.py", "def f(a, b):\n    for x in a:\n        if b:\n            h(x)\n\ndef h(x):\n    if x > 1:\n        k(x)\n\ndef k(x):\n    while x:\n        g(x)\n")]), [row("f", 10.0, 2, 0)]);
    assert_eq!(folded(&[("a.go", "package p\n\nfunc F(a []int, b bool) {\n\tfor _, x := range a {\n\t\tif b {\n\t\t\th(x)\n\t\t}\n\t}\n}\n\nfunc h(x int) {\n\tif x > 1 {\n\t\tk(x)\n\t}\n}\n\nfunc k(x int) {\n\tfor x > 0 {\n\t\tx--\n\t}\n}\n")]), [row("F", 10.0, 2, 0)]);
    assert_eq!(folded(&[("src/lib.rs", "pub fn f(a: &[u32], b: bool) {\n    for x in a {\n        if b {\n            h(*x);\n        }\n    }\n}\nfn h(x: u32) {\n    if x > 1 {\n        k(x);\n    }\n}\nfn k(mut x: u32) {\n    while x > 0 {\n        x -= 1;\n    }\n}\n"), ("Cargo.toml", "[package]\nname = \"p\"\nversion = \"0.1.0\"\n")]), [row("f", 10.0, 2, 0)]);
}

#[test]
fn a_condition_and_an_else_if_do_not_nest() {
    let h = "function h(x: number) {\n  if (x > 1) { g(x); }\n  return true;\n}\n";
    // What a condition calls runs before the branch.
    assert_eq!(folded(&[("a.ts", &format!("export function f(x: number) {{\n  if (h(x)) {{ g(x); }}\n}}\n{h}"))]), [row("f", 2.0, 1, 0)]);
    // One for the `if`, one for `else if`, and two for that in `h`.
    assert_eq!(folded(&[("a.ts", &format!("export function f(x: number) {{\n  if (x > 5) {{ g(x); }} else if (x > 4) {{ h(x); }}\n}}\n{h}"))])[0].1, 4.0);
}

#[test]
fn what_others_may_call_stays_a_function_of_its_own() {
    let h = "function h(x: number) {\n  if (x > 1) { g(x); }\n}\n";
    let own = |rest: &str| { let v = folded(&[("a.ts", &format!("export function f(x: number) {{ h(x); }}\n{h}{rest}"))]); v.iter().any(|r| r.0 == "h") };
    assert!(!own(""));
    assert!(own("export function f2(x: number) { h(x); }\n"), "a second caller");
    assert!(own("h(3);\n"), "code outside of functions");
    assert!(own("export function f2(x: number[]) { x.forEach(h); }\n"), "a value");
    assert!(!own("export function other(h: (n: number) => void) { h(2); }\n"), "another thing of that name");
    // Tests do not count as callers.
    let v = folded(&[("a.ts", &format!("export function f(x: number) {{ h(x); }}\nexport {h}")), ("a.test.ts", "import { h } from './a';\nfunction testIt() { h(1); }\ntestIt();\n")]);
    assert!(!v.iter().any(|r| r.0 == "h"), "{v:?}");
    // Two that only call each other, and one that calls itself.
    let v = folded(&[("a.ts", "function p(x: number) { if (x) { q(x - 1); } }\nfunction q(x: number) { if (x) { p(x - 1); } }\nexport function r(x: number) { if (x) { r(x - 1); } }\n")]);
    assert_eq!(v.len(), 2, "{v:?}");
    assert!(v.contains(&row("r", 1.0, 0, 0)) && v.iter().any(|x| x.2 == 1 && x.1 == 3.0), "{v:?}");
}

#[test]
fn a_change_that_only_moves_complexity_is_told_from_one_that_removes_it() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let simple = WHOLE.replace("function f", "function s");
    write(root, &[("a.ts", WHOLE), ("s.ts", &simple)]);
    git(root, &["init", "-q"]);
    commit(root, "one");
    write(root, &[("a.ts", &format!("import {{ h }} from './b';\n{OUTER}")), ("b.ts", INNER), ("s.ts", "export function s(a: number[], b: boolean) {\n  if (b) { a.forEach(g); }\n}\n")]);
    commit(root, "two");
    let a = open(root);
    let v = rows(run(&a, "complexity-changed", json!({ "from": "HEAD^", "to": "HEAD" })));
    assert_eq!(v, [["easier", "s", "s.ts:1", "5 → 2", "10 → 1", "10 → 1", ""], ["moved", "f", "a.ts:2", "5 → 3", "10 → 3", "10.0", "1, in 1 other file"]]);
    // The project's own number agrees.
    let limit = "[limits]\nhigh_cognitive = 5\n";
    write(root, &[("s.ts", &simple), ("aperture.toml", limit)]);
    let m = rows(run(&open(root), "measures", json!({ "from": "HEAD^" })));
    let of = |n: &str| m.iter().find(|r| r[0].contains(n)).unwrap_or_else(|| panic!("{n} in {m:?}"))[1..3].to_vec();
    assert_eq!(of("folded complexity above 5"), ["100.0%", "100.0%"]);
    assert_eq!(of("functions of cognitive complexity above 5"), ["2", "1"]);
}

#[test]
fn a_new_file_is_compared_with_earlier_new_ones() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(root, &[("src/index.ts", "export {};\n"), ("README.md", "x\n")]);
    git(root, &["init", "-q"]);
    commit(root, "start");
    for i in 1..=5 {
        write(root, &[(&format!("src/parts/p{i}.ts"), &format!("export const p{i} = {i};\n")), ("src/index.ts", &(1..=i).map(|k| format!("export * from './parts/p{k}';\n")).collect::<String>())]);
        if i == 2 { write(root, &[("README.md", "y\n")]); }
        commit(root, &format!("part {i}"));
    }
    write(root, &[("src/parts/p6.ts", "export const p6 = 6;\n")]);
    let a = open(root);
    let asked = |p: Value| { let Shape::Ranking { items, .. } = run(&a, "left-out", p).shape else { panic!() }; items.into_iter().map(|i| (i.label, i.extra["because"].as_str().unwrap().to_string())).collect::<Vec<_>>() };
    assert_eq!(asked(json!({})), [("src/index.ts".to_string(), "changed in 5 of the 5 commits that added a .ts file to src/parts".to_string())]);
    assert!(asked(json!({ "share": 0.6 })).is_empty());
    assert!(a.analyze("left-out", json!({ "share": 2 }).as_object().unwrap()).is_err());
    // With it, nothing is missing.
    write(root, &[("src/index.ts", "export * from './parts/p6';\n")]);
    a.refresh().unwrap();
    assert!(asked(json!({})).is_empty());
}
