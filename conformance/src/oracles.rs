//! Asks those who know. Each oracle is a program in `oracles/` that gets the
//! folder of a project with the cases in it and prints the lines of
//! `expected/<language>.tsv`. It also fails if a case is not a valid program.
use crate::{cases, flow, history, stamp};
use std::process::Command;

/// Where the TypeScript compiler is: `APERTURE_TEST_TYPESCRIPT`.
pub fn ask(language: &str) {
    let all = cases::read(language);
    let d = tempfile::tempdir().unwrap();
    let to = d.path().canonicalize().unwrap();
    let roots = if language == "git" { history::lay_out(&all, &to) } else { cases::lay_out(&all, &to, true) };
    let dir = cases::home().join("oracles");
    let mut lines: Vec<String> = vec![];
    for root in roots {
        let mut c = match language {
            "typescript" => { let mut c = Command::new("node"); c.arg(dir.join("typescript.cjs")).arg(std::env::var("APERTURE_TEST_TYPESCRIPT").expect("APERTURE_TEST_TYPESCRIPT: the folder of the package `typescript`")); c }
            "css" => { let mut c = Command::new("node"); c.arg(dir.join("css.cjs")).arg(std::env::var("APERTURE_TEST_LIGHTNINGCSS").expect("APERTURE_TEST_LIGHTNINGCSS: the folder of the package lightningcss")); c }
            "go" => { let mut c = Command::new("go"); c.arg("run").arg(dir.join("go.go")); c }
            l => { let mut c = Command::new(std::env::var("PYTHON").unwrap_or_else(|_| "python3".into())); c.arg(dir.join(format!("{l}.py"))); c }
        };
        c.arg(&root);
        if language == "go" { c.arg(dir.join("../../evals/references/truth_surface.go")); }
        let o = c.current_dir(&root).output().unwrap();
        eprint!("{}", String::from_utf8_lossy(&o.stderr));
        assert!(o.status.success(), "the {language} oracle failed");
        lines.extend(String::from_utf8(o.stdout).unwrap().lines().map(String::from));
    }
    lines.extend(flow::run(language, &all));
    // What is said of a place in several ways (systems, runs) is true together.
    let mut together: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> = Default::default();
    for l in &lines { let (k, a) = l.rsplit_once('\t').unwrap_or_else(|| panic!("not a fact: {l}")); together.entry(k.into()).or_default().extend(a.split(' ').map(String::from)); }
    lines = together.into_iter().map(|(k, a)| format!("{k}\t{}", a.into_iter().collect::<Vec<_>>().join(" "))).collect();
    lines = crate::derive::derive(lines);
    for l in &lines { assert!(crate::parse(l).is_some(), "not a fact: {l}"); }
    for c in &all { assert!(lines.iter().any(|l| l.split('\t').next() == Some(&c.name)), "the oracle says nothing about {}", c.name); }
    println!("{language}: {} facts about {} cases", lines.len(), all.len());
    lines.insert(0, stamp(&all));
    std::fs::write(cases::home().join("expected").join(format!("{language}.tsv")), lines.join("\n") + "\n").unwrap();
}
