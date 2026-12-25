//! What ran in tests, from the reports that a project names.
mod common;
use aperture_lib::Aperture;
use aperture_lib::model::*;
use common::*;
use serde_json::json;

const CODE: &str = "export function hard(a: number) {\n  if (a > 1) {\n    return 1;\n  }\n  return 2;\n}\nexport function easy() {\n  return 3;\n}\n";
const RAN: &str = "SF:/ci/work/src/a.ts\nDA:1,1\nDA:2,1\nDA:3,0\nDA:4,0\nDA:5,1\nDA:6,1\nDA:7,1\nDA:8,1\nDA:9,1\nend_of_record\nSF:/ci/libraries/src/a.ts\nDA:1,0\nend_of_record\nSF:/ci/work/src/b.ts\nDA:1,1\nend_of_record\n";

fn covered(a: &Aperture, q: &str) -> Vec<String> {
    let r = a.analyze("ask", json!({ "query": q }).as_object().unwrap()).unwrap();
    let Shape::Table { rows, .. } = r.shape else { panic!() };
    let mut v: Vec<String> = rows.iter().map(|r| r.iter().map(|c| c.as_str().map_or(c.to_string(), String::from)).collect::<Vec<_>>().join(" ")).collect();
    v.sort();
    v
}
fn ranked(a: &Aperture) -> (Vec<(String, f64)>, Vec<String>) {
    let r = a.analyze("untested", &Default::default()).unwrap();
    let Shape::Ranking { items, .. } = r.shape else { panic!() };
    (items.into_iter().map(|i| (i.label, i.value)).collect(), r.notes)
}

#[test]
fn what_ran_and_what_nobody_knows() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(root, &[("src/a.ts", CODE), ("src/b.ts", "export const b = 1;\n"), ("src/c.ts", "export function unmeasured() {}\n"), ("aperture.toml", "coverage = [\"lcov.info\"]\n")]);
    let a = open(root);
    // Named, but not written yet: nobody knows, and the page says why.
    assert_eq!(covered(&a, "find functions f where f.name = \"hard\" show f.name, f.coverage"), ["hard unknown"]);
    write(root, &[("lcov.info", RAN)]);
    assert_eq!(covered(&a, "find functions f where f.coverage < 100 or f.name = \"easy\" show f.name, f.coverage"), ["easy 100 yes", "hard 66 yes", "unmeasured unknown possibly"]);
    let (v, notes) = ranked(&a);
    assert_eq!(v, [("hard".to_string(), 2.1)]);
    assert!(notes.iter().any(|n| n.starts_with("Unknown for 1 of 3")), "{notes:?}");
    // A new run replaces the report, though no file of the project changed.
    write(root, &[("lcov.info", &RAN.replace("DA:3,0\nDA:4,0", "DA:3,1\nDA:4,1"))]);
    assert_eq!(covered(&a, "find functions f where f.name = \"hard\" show f.name, f.coverage"), ["hard 100"]);
    // What changes after that is unknown again, never 0.
    write(root, &[("src/a.ts", &CODE.replace("a > 1", "a > 2"))]);
    let f = std::fs::File::options().append(true).open(root.join("src/a.ts")).unwrap();
    f.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(60)).unwrap();
    a.refresh().unwrap();
    assert_eq!(covered(&a, "find functions f where f.name = \"hard\" show f.name, f.coverage"), ["hard unknown"]);
}

#[test]
fn changed_lines_that_did_not_run() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(root, &[("src/a.ts", "export function easy() {\n  return 3;\n}\n"), ("aperture.toml", "coverage = [\"lcov.info\"]\n")]);
    git(root, &["init", "-q", "-b", "main"]);
    commit(root, "one");
    write(root, &[("src/a.ts", CODE), ("src/c.ts", "export function unmeasured() {}\n"), ("lcov.info", RAN)]);
    let r = open(root).analyze("unrun-changes", &Default::default()).unwrap();
    let Shape::Findings { items } = &r.shape else { panic!() };
    assert_eq!(items.iter().map(|i| (i.at.path.as_str(), i.at.line, i.message.as_str())).collect::<Vec<_>>(), [("src/a.ts", 3, "lines 3–4 of hard did not run in any test")]);
    assert!(r.notes.iter().any(|n| n.starts_with("Unknown for 1 changed file")), "{:?}", r.notes);
}
