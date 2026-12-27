//! The cases: each a few lines of code that show one feature of a language.
//!
//! `cases/<language>/*.txt` holds many. `@ name feature tag…` begins one, and
//! `=== path` a file of it. All cases of a language are laid out side by side
//! in one project, each in a folder of its name, and read once; one tagged
//! `alone` gets a project to itself. `CASE` in a file stands for that name.
//! A line after `!! ` is broken code: oracles get an empty line there, so they
//! say what all around it must still be.
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Case { pub language: String, pub name: String, pub feature: String, pub tags: Vec<String>, pub files: Vec<(String, String)> }
impl Case {
    pub fn alone(&self) -> bool { self.tags.iter().any(|t| t == "alone") }
    /// Whether it asks where data goes: such a case gets the file of `ends`.
    pub fn about_data(&self) -> bool { self.feature.starts_with("flow.") }
}

/// Begins a broken line in what `read` gives.
const BROKEN: char = '\u{1}';
impl Case {
    /// The broken lines, as `case/path:line`.
    pub fn broken(&self) -> impl Iterator<Item = String> + '_ { self.files.iter().flat_map(move |(p, t)| t.lines().enumerate().filter(|(_, l)| l.starts_with(BROKEN)).map(move |(i, _)| format!("{}/{p}:{}", self.name, i + 1))) }
}

pub fn home() -> PathBuf { PathBuf::from(env!("CARGO_MANIFEST_DIR")) }

pub fn read(language: &str) -> Vec<Case> {
    let dir = home().join("cases").join(language);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())).map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "txt")).collect();
    files.sort();
    let mut out: Vec<Case> = vec![];
    for f in files {
        for l in std::fs::read_to_string(&f).unwrap().lines() {
            if let Some(h) = l.strip_prefix("@ ") {
                let mut w = h.split_whitespace().map(String::from);
                let (name, feature) = (w.next().unwrap(), w.next().unwrap_or_else(|| panic!("{h}: no feature")));
                assert!(out.iter().all(|c| c.name != name), "two cases are named {name}");
                out.push(Case { language: language.into(), name, feature, tags: w.collect(), files: vec![] });
            } else if let Some(c) = out.last_mut() {
                if let Some(p) = l.strip_prefix("=== ") { c.files.push((p.into(), String::new())); }
                else if let Some((_, t)) = c.files.last_mut() { match l.strip_prefix("!! ") { Some(l) => { t.push(BROKEN); t.push_str(l) } None => t.push_str(&l.replace("CASE", &c.name)) } t.push('\n'); }
            }
        }
    }
    for c in &mut out { if c.about_data() { let (p, t) = ends(language, false); c.files.push((p.into(), t.into())); } }
    for c in &mut out { for (_, t) in &mut c.files { let n = t.trim_end().len(); t.truncate(n); t.push('\n'); } }
    out
}

/// The file with `source` and `sink` for a language: as Aperture reads it, or as it is run, when the
/// sink tells where it was called and whether the mark is in what it got.
pub fn ends(language: &str, run: bool) -> (&'static str, &'static str) {
    match (language, run) {
        ("typescript", false) => ("io.ts", "export function source(): string { return \"MARK\"; }\nexport function sink(x: unknown): void {}\n"),
        ("typescript", true) => ("io.ts", "export function source() { return \"MARK\"; }\nexport const sink = { at: (p: string) => (x: any) => console.log(\"AT\", p, require(\"util\").inspect(x, { depth: null }).includes(\"MARK\")) };\n"),
        ("python", false) => ("io.py", "def source(): return \"MARK\"\ndef sink(x): pass\n"),
        ("python", true) => ("io.py", "import os, sys\ndef source(): return \"MARK\"\ndef sink(x):\n    f = sys._getframe(1)\n    print(\"AT\", f\"{os.path.basename(f.f_code.co_filename)}:{f.f_lineno}\", \"MARK\" in repr(x))\n"),
        ("go", false) => ("io/io.go", "package io\n\nfunc Source() string { return \"MARK\" }\nfunc Sink(x any)      {}\n"),
        ("go", true) => ("io/io.go", "package io\n\nimport (\n\t\"fmt\"\n\t\"path/filepath\"\n\t\"runtime\"\n\t\"strings\"\n)\n\nfunc Source() string { return \"MARK\" }\nfunc Sink(x any) {\n\t_, f, l, _ := runtime.Caller(1)\n\tfmt.Printf(\"AT %s:%d %v\\n\", filepath.Base(f), l, strings.Contains(fmt.Sprintf(\"%+v\", x), \"MARK\"))\n}\n"),
        ("rust", false) => ("src/io.rs", "pub fn source() -> String { \"MARK\".to_string() }\npub fn sink<T: std::fmt::Debug>(_x: T) {}\n"),
        ("rust", true) => ("src/io.rs", "pub fn source() -> String { \"MARK\".to_string() }\n#[track_caller]\npub fn sink<T: std::fmt::Debug>(x: T) { let l = std::panic::Location::caller(); println!(\"AT {}:{} {}\", l.file(), l.line(), format!(\"{x:?}\").contains(\"MARK\")); }\n"),
        (l, _) => panic!("{l}: no file for cases about data"),
    }
}

/// What a project of this language needs around the cases.
fn around(language: &str, cases: &[&Case]) -> Vec<(String, String)> {
    match language {
        "go" if cases.iter().any(|c| c.files.iter().any(|f| f.0.ends_with("go.mod"))) => vec![],
        "go" => vec![("go.mod".into(), "module pool\n\ngo 1.24\n".into())],
        "rust" => {
            let own = |c: &Case| c.files.iter().any(|f| f.0 == "Cargo.toml");
            let mut out: Vec<(String, String)> = cases.iter().filter(|c| !own(c)).map(|c| (format!("{}/Cargo.toml", c.name), format!("[package]\nname = \"{}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n", c.name))).collect();
            let all: Vec<String> = cases.iter().flat_map(|c| if own(c) { c.files.iter().filter(|f| f.0.ends_with("Cargo.toml") && f.1.contains("[package]")).map(|f| format!("\"{}/{}\"", c.name, f.0.trim_end_matches("Cargo.toml").trim_end_matches('/'))).collect() } else { vec![format!("\"{}\"", c.name)] }).collect();
            out.push(("Cargo.toml".into(), format!("[workspace]\nresolver = \"3\"\nmembers = [{}]\n", all.join(", "))));
            out
        }
        _ => vec![],
    }
}

/// Writes the cases below `to` and returns the projects they make, `whole`
/// without the broken lines.
pub fn lay_out(cases: &[Case], to: &Path, whole: bool) -> Vec<PathBuf> {
    let (alone, pooled): (Vec<&Case>, Vec<&Case>) = cases.iter().partition(|c| c.alone());
    let mut roots = vec![];
    let mut put = |root: PathBuf, cases: &[&Case]| {
        if cases.is_empty() { return }
        let files = cases.iter().flat_map(|c| c.files.iter().map(|(p, t)| (format!("{}/{p}", c.name), t.split_inclusive('\n').map(|l| match l.strip_prefix(BROKEN) { Some(_) if whole => "\n", Some(l) => l, None => l }).collect::<String>()))).chain(around(&cases[0].language, cases));
        for (p, t) in files { let p = root.join(p); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, t).unwrap(); }
        roots.push(root);
    };
    put(to.join("pool"), &pooled);
    for c in alone { put(to.join(format!("alone-{}", c.name)), &[c]); }
    roots
}
