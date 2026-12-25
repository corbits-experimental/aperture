//! Every kind of node a grammar can produce is described, so that new
//! versions of a grammar cannot add code that is silently passed over.
use aperture_module_api::LanguageModule;

fn check(m: &dyn LanguageModule, paths: &[&str]) {
    let known: Vec<&str> = m.vocabulary().flow.forms.iter().flat_map(|f| f.0).copied().collect();
    let mut real: Vec<String> = vec![];
    for p in paths {
        let t = m.parse(p, "").unwrap();
        let l = t.language();
        let missing: Vec<&str> = (0..l.node_kind_count() as u16).filter(|i| l.node_kind_is_named(*i) && l.node_kind_is_visible(*i)).filter_map(|i| l.node_kind_for_id(i)).filter(|k| !known.contains(k)).collect();
        real.extend((0..l.node_kind_count() as u16).filter_map(|i| l.node_kind_for_id(i)).map(String::from));
        assert!(missing.is_empty(), "{p}: {missing:?}");
    }
    let gone: Vec<&&str> = known.iter().filter(|k| !real.iter().any(|r| r == *k)).collect();
    assert!(gone.is_empty(), "not in the grammar: {gone:?}");
    let mut twice = known.clone();
    twice.sort_unstable();
    let n = twice.len();
    twice.dedup();
    assert_eq!(n, twice.len(), "a kind is described twice");
}
#[test]
fn typescript() { check(&aperture_lang_typescript::TypeScript, &["a.ts", "a.tsx", "a.js"]); }
#[test]
fn rust() { check(&aperture_lang_rust::Rust, &["a.rs"]); }
#[test]
fn python() { check(&aperture_lang_python::Python, &["a.py"]); }
#[test]
fn go() { check(&aperture_lang_go::Go, &["a.go"]); }
