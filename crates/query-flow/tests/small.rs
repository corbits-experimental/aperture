//! Small programs, each about one way in which a value is kept apart from
//! others, or is not lost: `small.txt` has them, each after a line
//! `== language name`. Of its sinks, `y-…` must be found from `source()` and
//! `n-…` must not. `x-…` is found but should not be: once it no longer is,
//! call it `n-…`.

use aperture_lib::model::*;

fn ask(ap: &aperture_lib::Aperture, q: &str) -> (Vec<String>, Vec<Vec<String>>) {
    let q = serde_json::json!({ "query": q });
    let Shape::Table { columns, rows } = ap.analyze("ask", q.as_object().unwrap()).unwrap().shape else { panic!() };
    (columns, rows.into_iter().map(|r| r.iter().map(|v| v.as_str().map_or(v.to_string(), str::to_string)).collect()).collect())
}
fn project(file: &str, code: &str) -> (tempfile::TempDir, aperture_lib::Aperture) {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join(file);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, code).unwrap();
    let ap = aperture_lib::Aperture::with(d.path(), Default::default(), aperture_lib::modules(), aperture_lib::memory_stores(d.path())).unwrap();
    ap.refresh().unwrap();
    (d, ap)
}
#[test]
fn small_programs() {
    let all: Vec<&str> = include_str!("small.txt").split("== ").filter(|c| !c.trim().is_empty()).collect();
    let bad: Vec<String> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..4).map(|n| { let all = &all; s.spawn(move || all.iter().skip(n).step_by(4).flat_map(|c| {
            let (head, code) = c.split_once('\n').unwrap();
            let file = match head.split(' ').next().unwrap() { "rs" => "src/main.rs", "go" => "main.go", "py" => "main.py", "ts" => "src/main.ts", l => panic!("no language `{l}`") };
            let (_d, ap) = project(file, code);
            let sinks: std::collections::BTreeSet<&str> = code.split("sink(\"").skip(1).map(|s| s.split('"').next().unwrap()).collect();
            assert!(!sinks.is_empty(), "{head}");
            sinks.into_iter().filter_map(|id| {
                let found = !ask(&ap, &format!("find data path from `source()` to `sink(\"{id}\", $$$)`")).1.is_empty();
                (found == id.starts_with("n-")).then(|| format!("{head} {id}: {}", if found { "found" } else { "not found" }))
            }).collect::<Vec<_>>()
        }).collect::<Vec<_>>()) }).collect();
        threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
/// `likely` needs no guess, `possibly` does, and the surest come first.
#[test]
fn how_sure_a_path_is() {
    let (_d, ap) = project("src/main.ts", "const box = { a: source(), b: '' };\nfunction put(o, k) { sink('guess', foreign(o.a)); sink('item', o[k()]); }\nput(box, other);\nconst c = cond ? box : { a: '' };\nc.b = 'x';\nlet s = '';\nif (cond) { s = source(); }\nsink('sure', source());\nconst kept = { v: source() };\nsee(kept);\nsink('kept', kept.v);\n");
    let (columns, rows) = ask(&ap, "find data path from `source()` to `sink($$$)`");
    let at = columns.iter().position(|c| c == "certain").unwrap();
    let got: Vec<String> = rows.iter().map(|r| format!("{} {}", r[0].split('\'').nth(1).unwrap(), r[at])).collect();
    assert_eq!(got, ["sure yes", "kept likely", "guess possibly", "item possibly"], "{rows:?}");
    for r in &rows { assert_eq!(r[1].contains("??"), r[at] == "possibly", "{r:?}"); }
}
