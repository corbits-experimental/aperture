//! What is kept between questions must never show: after any edits, a process
//! that stays answers like one that has just begun.

use aperture_lib::Aperture;
use serde_json::{Map, json};
use std::path::Path;

const NAMES: usize = 4;
/// Files that hand a value on to each other in changing ways, also through
/// functions kept in a list or an object.
fn file(me: usize, r: &mut impl FnMut(usize) -> usize) -> String {
    let mut s: String = (0..NAMES).filter(|i| *i != me).map(|i| format!("import {{ f{i}, on{i}, box{i} }} from './m{i}';\n")).collect();
    // Moves everything below without changing what it means.
    for _ in 0..r(3) { s += "// moved\n"; }
    s += &format!("export const on{me} = [];\nexport const box{me} = {{ go: (v) => {} }};\n", ["v", "f1(v)", "0"][r(3)].replace("f1", if me == 1 { "f2" } else { "f1" }));
    let other = (me + 1 + r(NAMES - 1)) % NAMES;
    s += &format!("export function f{me}(a) {{ {} }}\n", ["return a;".to_string(), format!("return f{other}(a);"), format!("for (const h of on{other}) h(a); return 0;"), format!("return box{other}.go(a);"), "return 1;".into()][r(5)]);
    s += &["".into(), format!("on{me}.push((x) => sink(x));\n"), format!("function u(req) {{ sink(f{other}(req.x)); }}\n"), format!("function u(req) {{ f{other}(req.x); }}\non{me}.push(f{other});\n")][r(4)];
    s
}
fn open(d: &Path) -> Aperture { Aperture::with(d, aperture_lib::read_config(d).unwrap(), aperture_lib::modules(), aperture_lib::memory_stores(d)).unwrap() }
fn answers(a: &Aperture) -> Vec<String> {
    ["find data path from `req.x` to `sink($$$)`", "find data path from `req.x` to `h`", "find execution path from entry to `sink($$$)`"].iter().map(|q| {
        let r = a.analyze("ask", &Map::from_iter([("query".into(), json!(q))])).unwrap();
        let mut rows: Vec<String> = a.render(&r, "text").unwrap().lines().map(String::from).collect();
        rows.sort();
        format!("{q}\n{}", rows.join("\n"))
    }).collect()
}
#[test]
fn a_process_that_stays_answers_like_a_new_one() {
    std::thread::scope(|s| for t in 0..8u64 { s.spawn(move || for i in 0..12 {
        let seed = t * 100 + i;
        let mut x = seed * 2 + 1;
        let mut r = |n: usize| { x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (x >> 33) as usize % n };
        let d = tempfile::tempdir().unwrap();
        for i in 0..NAMES { std::fs::write(d.path().join(format!("m{i}.ts")), file(i, &mut r)).unwrap(); }
        let stays = open(d.path());
        stays.refresh().unwrap();
        for step in 0..8 {
            // The first question after a change can come upon a file that is
            // different for just that moment.
            if r(3) == 0 {
                let i = r(NAMES);
                let to = d.path().join(format!("m{i}.ts"));
                let old = std::fs::read(&to).unwrap();
                std::fs::write(&to, file(i, &mut r)).unwrap();
                answers(&stays);
                std::fs::write(&to, old).unwrap();
                stays.refresh().unwrap();
            }
            assert_eq!(answers(&stays), { let new = open(d.path()); new.refresh().unwrap(); answers(&new) }, "seed {seed}, step {step}");
            let i = r(NAMES);
            let to = d.path().join(format!("m{i}.ts"));
            let old = std::fs::read(&to).unwrap();
            std::fs::write(&to, file(i, &mut r)).unwrap();
            match r(4) {
                // Asked before the index has seen it: the answer may be odd,
                // but nothing of it may stay.
                0 => { answers(&stays); }
                // And changed back again.
                1 => { answers(&stays); std::fs::write(&to, old).unwrap(); }
                _ => {}
            }
            stays.refresh().unwrap();
        }
    }); });
}
