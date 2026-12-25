//! What a use leads to, in small projects of several packages with the ways
//! to import, rename and pass things on that real ones have. In
//! `links/*.txt`, `//> name=file` after a line says where that name on it is
//! defined; `-` is outside of the project.

use aperture_lib::Aperture;
use std::collections::{BTreeMap, BTreeSet};

fn check(text: &str, comment: &str) {
    let d = tempfile::tempdir().unwrap();
    let mut files: BTreeMap<&str, String> = BTreeMap::new();
    let mut now = "";
    for l in text.lines() { if let Some(p) = l.strip_prefix("=== ") { now = p; files.insert(p, String::new()); } else { let f = files.get_mut(now).unwrap(); f.push_str(l); f.push('\n'); } }
    for (p, s) in &files { let p = d.path().join(p); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, s).unwrap(); }
    let a = Aperture::with(d.path(), Default::default(), aperture_lib::modules(), aperture_lib::memory_stores(d.path())).unwrap();
    a.refresh().unwrap();
    let g = a.code_graph().unwrap();
    let mut wrong = vec![];
    for (p, s) in &files {
        for (n, l) in s.lines().enumerate() {
            let Some((_, all)) = l.split_once(comment) else { continue };
            let mut got: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
            for e in g.edges().filter(|e| e.path() == *p && e.line as usize == n + 1 && e.kind.is_use()) {
                if let Some(to) = g.idx(e.dst()) && let Some(name) = s.get(e.start as usize..e.end as usize) { got.entry(name).or_default().insert(g.at(to).path()); }
            }
            for w in all.split_whitespace() {
                let (name, to) = w.split_once('=').unwrap();
                let want: BTreeSet<&str> = if to == "-" { BTreeSet::new() } else { BTreeSet::from([to]) };
                let is = got.get(name).cloned().unwrap_or_default();
                if is != want { wrong.push(format!("{p}:{}: {name} leads to {is:?}, not {to}", n + 1)); }
            }
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}
#[test]
fn typescript() { check(include_str!("links/typescript.txt"), "//>"); }
#[test]
fn rust() { check(include_str!("links/rust.txt"), "//>"); }
#[test]
fn go() { check(include_str!("links/go.txt"), "//>"); }
#[test]
fn python() { check(include_str!("links/python.txt"), "#>"); }
