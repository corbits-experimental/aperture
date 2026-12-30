//! `cargo xtask layers`: fail when a crate depends on a layer it may not use,
//! or when shared code tests for a language by its name.

mod predicates;
use serde_json::Value;
use std::process::{Command, exit};

/// (layer, may name concrete modules)
fn layer(name: &str, dir: &str) -> Option<u8> {
    Some(match name {
        "aperture-model" => 0,
        "aperture-store-api" | "aperture-module-api" | "aperture-syntax-kit" | "aperture-sidecar" => 1,
        "aperture-core" | "aperture-flow" => 2,
        "aperture-render" | "aperture-plugin-host" | "aperture-watch" | "aperture-query" => 3,
        "aperture-engine" => 4,
        _ if JOINS.contains(&name) => 4,
        _ if dir.contains("/crates/feature/") => 5,
        "aperture-lib" => 6,
        "aperture-service" => 7,
        "aperture-mcp" => 8,
        "aperture-code" => 9,
        "aperture-testkit" | "aperture-conformance" | "xtask" => return None,
        _ if ["store", "vcs", "view", "lang", "analysis"].iter().any(|k| dir.contains(&format!("/crates/{k}/"))) => 3,
        _ => { eprintln!("{name} has no layer; add it to xtask"); exit(1) }
    })
}
/// Crates that make one module out of two others. Neither of those knows of
/// it, and like any module it is named only by the facade.
const JOINS: &[&str] = &["aperture-query-flow"];
/// Third-party crates that would put a backend in the wrong layer.
const CONFINED: &[(&str, &[&str])] = &[
    ("lbug", &["aperture-store-ladybug"]), ("tantivy", &["aperture-store-tantivy"]), ("redb", &["aperture-store-redb"]),
    ("tsink", &["aperture-store-tsink"]), ("duckdb", &["aperture-store-duckdb"]), ("scip", &["aperture-view-scip"]),
];

/// Lines of a crate's own code that contain a language's name as a text. What
/// differs between languages belongs in the `Semantics` of each module.
fn languages(dir: &std::path::Path, bad: &mut u32) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path()) {
        if f.is_dir() { languages(&f, bad); continue; }
        if f.extension().is_none_or(|e| e != "rs") { continue; }
        let src = std::fs::read_to_string(&f).unwrap_or_default();
        // Tests may use any language as an example.
        for (i, l) in src.split("#[cfg(test)]").next().unwrap_or("").lines().enumerate().filter(|(_, l)| !l.trim_start().starts_with("//")) {
            if let Some(n) = LANGUAGES.iter().find(|n| l.contains(&format!("\"{n}\""))) {
                eprintln!("violation: {}:{}: \"{n}\" in code that all languages share; describe the difference in `Semantics`", f.display(), i + 1);
                *bad += 1;
            }
        }
    }
}
const LANGUAGES: &[&str] = &["typescript", "javascript", "python", "rust", "go"];
/// Crates that every language goes through.
const SHARED: &[&str] = &["aperture-model", "aperture-store-api", "aperture-module-api", "aperture-syntax-kit", "aperture-core", "aperture-flow", "aperture-engine", "aperture-query", "aperture-query-flow"];

fn main() {
    let out = Command::new("cargo").args(["metadata", "--no-deps", "--format-version", "1"]).output().expect("cargo metadata");
    let meta: Value = serde_json::from_slice(&out.stdout).expect("metadata json");
    let pkgs = meta["packages"].as_array().unwrap();
    let mut bad = predicates::check(std::path::Path::new(meta["workspace_root"].as_str().unwrap()),pkgs);
    let find = |n: &str| pkgs.iter().find(|p| p["name"] == n);
    for p in pkgs {
        let name = p["name"].as_str().unwrap();
        let Some(from) = layer(name, p["manifest_path"].as_str().unwrap()) else { continue };
        if SHARED.contains(&name) { languages(&std::path::Path::new(p["manifest_path"].as_str().unwrap()).with_file_name("src"), &mut bad); }
        for d in p["dependencies"].as_array().unwrap() {
            if d["kind"] == "dev" { continue }
            let dep = d["name"].as_str().unwrap();
            if let Some((_, ok)) = CONFINED.iter().find(|c| c.0 == dep) && !ok.contains(&name) {
                eprintln!("violation: {name} uses {dep}, which only {ok:?} may");
                bad += 1;
            }
            let Some(q) = find(dep) else { continue };
            let why = match layer(dep, q["manifest_path"].as_str().unwrap()) {
                None => Some("test-only crates may not be shipped"),
                Some(1) if from == 1 => (name != "aperture-syntax-kit" && name != "aperture-module-api").then_some("ports may not depend on each other"),
                Some(to) if to >= from => Some("dependencies must point to a lower layer"),
                Some(2) if name == "aperture-engine" => Some("the engine provides facts; abilities are built on them"),
                Some(3) if from != 6 && !JOINS.contains(&name) => Some("only the facade may name concrete modules"),
                Some(4) if from != 6 && JOINS.contains(&dep) => Some("only the facade may name concrete modules"),
                Some(5) if from != 6 => Some("only the facade may name features"),
                _ => None,
            };
            if let Some(w) = why {
                eprintln!("violation: {name} (L{from}) -> {dep}: {w}");
                bad += 1;
            }
        }
    }
    if bad > 0 { eprintln!("{bad} layering violation(s)"); exit(1) }
    println!("layering ok: {} crates", pkgs.len());
}
