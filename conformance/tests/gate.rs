//! Nothing that was right may become wrong, and what becomes right is kept.
use aperture_conformance::*;

fn gate(language: &str) {
    let (cases, checked) = check(language);
    let named = features();
    for c in &cases { for f in std::iter::once(&c.feature) { assert!(named.iter().any(|n| &n.0 == f && n.1.iter().any(|l| l == language)), "{}: features.txt has no {f} for {language}", c.name); } }
    let (worse, better) = differences(language, &checked);
    let worse: Vec<String> = worse.iter().map(show).collect();
    assert!(worse.is_empty() && better.is_empty(), "\n{} not as before:\n{}\n{} no longer a gap (keep it with `cargo run -p aperture-conformance -- accept {language}`):\n{}\n", worse.len(), worse.join("\n"), better.len(), better.join("\n"));
}
#[test] fn typescript() { gate("typescript"); }
#[test] fn go() { gate("go"); }
#[test] fn css() { gate("css"); }
#[test] fn rust() { gate("rust"); }
#[test] fn python() { gate("python"); }
#[test] fn git() { gate("git"); }
