//! Two versions of a project side by side.
mod common;
use aperture_lib::Aperture;
use aperture_lib::model::*;
use common::*;
use serde_json::{Value, json};

fn rows(a: &Aperture, id: &str, p: Value) -> Vec<Vec<String>> {
    let r = a.analyze(id, p.as_object().unwrap()).unwrap();
    let Shape::Table { rows, .. } = r.shape else { panic!("{id}") };
    rows.iter().map(|r| r.iter().map(|c| c.as_str().map_or(c.to_string(), String::from)).collect()).collect()
}
const LONG: &str = "(a: number) {\n  let n = 0;\n  for (let i = 0; i < a; i++) {\n    if (i % 2) { n += i; } else { n -= i; }\n  }\n  return n * 2 + 1;\n}\n";
fn project() -> (tempfile::TempDir, Aperture) {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let heavy = |n: usize| format!("import './h{}';\nexport const h{n} = {n};\n", n + 1);
    let mut files: Vec<(String, String)> = (0..7).map(|n| (format!("src/heavy/h{n}.ts"), heavy(n))).collect();
    files.push(("src/heavy/h7.ts".into(), "export const h7 = 7;\n".into()));
    files.push(("src/a.ts".into(), format!("import {{ b }} from './b';\nexport const a = b;\nfunction first{LONG}export const x = first(1);\n")));
    files.push(("src/b.ts".into(), format!("import {{ a }} from './a';\nexport const b = 1;\nexport const y = () => a;\nexport function second{LONG}")));
    files.push(("src/user.ts".into(), "import { a } from './a';\nexport const u = a;\n".into()));
    files.push(("aperture.toml".into(), "[[measure]]\nid = \"firsts\"\nlabel = \"functions called first\"\nbetter = \"lower\"\nquery = \"find functions f where f.name = \\\"first\\\"\"\n".into()));
    write(root, &files.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect::<Vec<_>>());
    git(root, &["init", "-q", "-b", "main"]);
    commit(root, "one");
    // The cycle and one copy go; `a` takes the heavy directory in. `user` moves.
    write(root, &[("src/a.ts", "import './heavy/h0';\nimport { second } from './b';\nexport const a = 1;\nexport const x = second(1);\n"), ("src/b.ts", &format!("export const b = 1;\nexport function second{LONG}"))]);
    git(root, &["mv", "src/user.ts", "src/moved.ts"]);
    commit(root, "two");
    let a = open(root);
    (d, a)
}

#[test]
fn numbers_of_two_versions() {
    let (_d, a) = project();
    let v = rows(&a, "measures", json!({ "from": "HEAD^", "to": "HEAD" }));
    let get = |v: &[Vec<String>], n: &str| v.iter().find(|r| r[0] == n).unwrap_or_else(|| panic!("{n} in {v:?}"))[1..].join(" ");
    assert_eq!(get(&v, "files in dependency cycles"), "2 0 better");
    assert_eq!(get(&v, "copied functions"), "1 0 better");
    assert_eq!(get(&v, "functions called first"), "1 0 better");
    // The files as they are now are the same version.
    assert_eq!(v, rows(&a, "measures", json!({ "from": "HEAD^" })));
    // Back again is the mirror image.
    let back = rows(&a, "measures", json!({ "from": "HEAD", "to": "HEAD^" }));
    for (x, y) in v.iter().zip(&back) {
        if y[1] == y[2] && x[1] != x[2] { continue; }
        assert_eq!((&x[1], &x[2]), (&y[2], &y[1]), "{x:?} {y:?}");
    }
}

#[test]
fn what_came_and_what_went() {
    let (_d, a) = project();
    let p = json!({ "from": "HEAD^", "to": "HEAD" });
    // A file that only moved imports what it did.
    assert_eq!(rows(&a, "imports-changed", p.clone()), [["new", "src/a.ts:1", "src/heavy/h0.ts"], ["gone", "src/b.ts:1", "src/a.ts"]]);
    assert_eq!(rows(&a, "reach-grew", p.clone()), [["src/a.ts", "1", "9", "line 1, src/heavy/h0.ts", "1"]]);
    let gone = rows(&a, "copies-removed", p.clone());
    assert_eq!(gone, [["first", "src/a.ts", "second", "src/b.ts"]]);
    let r = a.analyze("review", p.as_object().unwrap()).unwrap();
    let Shape::Sections { sections } = &r.shape else { panic!() };
    let titles: Vec<&str> = sections.iter().map(|s| s.title.as_str()).collect();
    assert!(titles.contains(&"Before and after") && titles.contains(&"Copies that are gone") && !titles.contains(&"Functions that got harder or easier"), "{titles:?}");
    assert!(r.notes.iter().any(|n| n.starts_with("Nothing in: ") && n.contains("Functions that got harder or easier")), "{:?}", r.notes);
}

/// A version against itself differs in nothing.
#[test]
fn the_same_version_twice() {
    let (_d, a) = project();
    let p = json!({ "from": "HEAD" });
    assert!(rows(&a, "measures", p.clone()).iter().all(|r| r[1] == r[2] && r[3].is_empty()));
    for id in ["imports-changed", "reach-grew", "copies-removed", "complexity-changed"] { assert_eq!(rows(&a, id, p.clone()), Vec::<Vec<String>>::new(), "{id}"); }
}

/// A version too large to open is said to be, and what does not need it still answers.
#[test]
fn a_limit_on_old_versions() {
    let (d, _) = project();
    let text = std::fs::read_to_string(d.path().join("aperture.toml")).unwrap();
    std::fs::write(d.path().join("aperture.toml"), format!("{text}\n[limits]\nversion_files = 3\n")).unwrap();
    let a = open(d.path());
    let p = json!({ "from": "HEAD^", "to": "HEAD" });
    let e = a.analyze("measures", p.as_object().unwrap()).unwrap_err().to_string();
    assert!(e.contains("version_files"), "{e}");
    let r = a.analyze("review", p.as_object().unwrap()).unwrap();
    assert!(r.notes.iter().any(|n| n.contains("version_files") && n.contains("as they are now")), "{:?}", r.notes);
    let Shape::Sections { sections } = r.shape else { panic!() };
    assert!(sections.iter().any(|s| s.title == "Changed symbols, most depended on first") || sections.len() > 3, "{:?}", sections.iter().map(|s| &s.title).collect::<Vec<_>>());
}

/// What a change leaves behind is not in its diff.
#[test]
fn what_lost_its_last_use() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(root, &[
        ("package.json", "{\"private\": true}"),
        ("parts.ts", "export const kept = () => 1;\nconst two = 2;\nexport const dropped = () => two;\nexport const checked = () => 3;\nexport const never = () => 4;\n"),
        ("parts.test.ts", "import { checked } from './parts';\ntest('it', () => { checked(); });\n"),
        ("main.ts", "import { kept, dropped, checked } from './parts';\nimport Screen from './screen';\nkept(Screen); dropped(); checked();\n"),
        ("screen.ts", "function Screen() {}\nexport default Screen;\n"),
        ("all.ts", "export { dropped } from './parts';\n"),
        ("box.module.css", ".box { top: 0; }\n.gone { top: 0; }\n"),
        ("box.tsx", "import styles from './box.module.css';\nimport { kept } from './parts';\nkept(<i className={styles.box} id={styles.gone} />);\n"),
    ]);
    git(root, &["init", "-q", "-b", "main"]);
    commit(root, "one");
    write(root, &[
        ("main.ts", "import { kept } from './parts';\nkept();\n"),
        ("fresh.ts", "export const early = () => 5;\n"),
        ("box.stories.tsx", "import './box';\nexport const Plain = {};\n"),
        ("box.tsx", "import styles from './box.module.css';\nimport { kept } from './parts';\nkept(<i className={styles.box} />);\n"),
    ]);
    commit(root, "two");
    let a = open(root);
    let said = |p: Value| -> Vec<String> {
        let Shape::Findings { items } = a.analyze("lost-uses", p.as_object().unwrap()).unwrap().shape else { panic!() };
        let mut v: Vec<String> = items.iter().map(|i| format!("{} {}", i.rule, i.message.split(' ').nth(1).unwrap())).collect();
        v.sort();
        v
    };
    assert_eq!(said(json!({ "from": "HEAD^", "to": "HEAD" })), ["added-unused early", "lost-last-use dropped", "lost-last-use gone", "only-leftovers-use two", "only-tests-use checked"]);
    assert_eq!(said(json!({ "from": "HEAD", "to": "HEAD" })), Vec::<String>::new());
}
