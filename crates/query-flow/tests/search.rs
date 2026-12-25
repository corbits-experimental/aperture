//! How a search is made must not show in the answer: what narrows it changes
//! nothing, and what it had to leave open is not told as certain.

use aperture_lib::Aperture;
use aperture_model::limits::Limits;
use serde_json::{Map, json};
use std::path::Path;

fn open(d: &Path, limits: &[(&str, u64)]) -> Aperture {
    let mut c = aperture_lib::read_config(d).unwrap();
    c.limits = Limits::new(limits.iter().map(|(n, v)| (n.to_string(), *v)));
    let a = Aperture::with(d, c, aperture_lib::modules(), aperture_lib::memory_stores(d)).unwrap();
    a.refresh().unwrap();
    a
}
/// Each row as text; those that are not certain say so.
fn rows(a: &Aperture, q: &str) -> Vec<String> {
    let r = a.analyze("ask", &Map::from_iter([("query".into(), json!(q)), ("limit".into(), json!(9000))])).unwrap();
    let t = serde_json::to_value(&r).unwrap();
    let find = t.pointer("/data/rows").or_else(|| t.pointer("/shape/rows")).or_else(|| t.get("rows")).unwrap_or_else(|| panic!("{t}"));
    let mut v: Vec<String> = find.as_array().unwrap().iter().map(|r| r.to_string()).collect();
    v.sort();
    v
}

#[test]
fn a_search_that_stopped_early_does_not_say_no() {
    let d = tempfile::tempdir().unwrap();
    // The first one leads to hundreds of places, the second to one.
    let long: String = (1..300).map(|i| format!("  const v{i} = v{};\n", i - 1)).collect();
    std::fs::write(d.path().join("a.ts"), format!("export function long() {{\n  const v0 = begin(1);\n{long}  end(v299);\n}}\nexport function short() {{ const x = begin(2); end(x); }}\nexport function none() {{ const x = begin(3); other(3); }}\n")).unwrap();
    let not = "find `begin($_)` b where not data path from b to `end($_)`";
    let all = rows(&open(d.path(), &[]), not);
    assert!(all.len() == 1 && all[0].contains("begin(3)") && !all[0].contains("possibly"), "{all:?}");
    let some = rows(&open(d.path(), &[("data_steps", 50)]), not);
    assert_eq!(some.len(), 2, "{some:?}");
    assert!(some.iter().any(|r| r.contains("begin(1)") && r.contains("possibly")), "{some:?}");
    // Each start has steps of its own, so this one is still told for certain.
    assert!(some.iter().any(|r| r.contains("begin(3)") && !r.contains("possibly")), "{some:?}");
}

#[test]
fn an_execution_path_is_the_same_whatever_is_named_first() {
    let d = tempfile::tempdir().unwrap();
    for f in 0..3 {
        let code: String = (0..12).map(|i| {
            let (a, b) = (i % 4, (i * 7 + f) % 5);
            format!("export function f{i}(q: any) {{\n  open({i});\n  if (q.a{a}) {{ {} }}\n  for (const x of q) {{ if (x.b{b}) {{ {} }} work({i}); }}\n  const g = () => {{ open({i}0); if (q) return; shut({i}0); }};\n  shut({i});\n}}\n",
                ["return;", "throw q;", "work(9);", "shut(8);"][a], ["break;", "continue;", "return x;", "shut(7);", "open(6);"][b])
        }).collect();
        std::fs::write(d.path().join(format!("m{f}.ts")), code).unwrap();
    }
    let a = open(d.path(), &[]);
    for avoid in ["", " avoiding `work($_)`"] {
        // Both by themselves; one after the other, each way; and all at once.
        let both = rows(&a, &format!("find `open($_)` x, `shut($_)` y where execution path from x to y{avoid}"));
        let back = rows(&a, &format!("find `shut($_)` y, `open($_)` x where execution path from x to y{avoid} show x, y"));
        assert!(both.len() > 50, "{}", both.len());
        assert_eq!(both.len(), back.len(), "{avoid}");
        let from = rows(&a, &format!("find `open($_)` x where execution path from x to `shut($_)`{avoid}"));
        let mut first: Vec<String> = both.iter().map(|r| serde_json::from_str::<Vec<serde_json::Value>>(r).unwrap()[0].to_string()).collect();
        first.dedup();
        assert_eq!(from.len(), first.len(), "{avoid}");
        // What gets to the end without it is what does not all pass it.
        for end in ["entry to x", "x to exit"] {
            let free = rows(&a, &format!("find `open($_)` x where execution path from {end}{avoid}"));
            let kept = rows(&a, &format!("find `open($_)` x where not execution path from {end}{avoid}"));
            assert_eq!(free.len() + kept.len(), rows(&a, "find `open($_)` x").len(), "{end}{avoid}");
        }
    }
}
