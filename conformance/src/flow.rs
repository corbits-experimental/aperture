//! Cases about data: whether what `source()` gives reaches a `sink(…)`. Those
//! of a feature `flow.…` get a file with the two, and are run by the oracle,
//! which looks at what each sink is given.
use crate::cases::{self, Case};
use std::collections::BTreeMap;
use std::process::Command;

/// The file for a language: as Aperture reads it, or as it is run, when the
/// sink tells where it was called and whether the mark is in what it got.
pub fn file(language: &str, run: bool) -> (&'static str, &'static str) {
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
pub fn is(c: &Case) -> bool { c.feature.starts_with("flow.") }

/// Runs the cases: at which sinks the mark was seen, and at which it was not.
pub fn run(language: &str, all: &[Case]) -> Vec<String> {
    let mine: Vec<Case> = all.iter().filter(|c| is(c)).cloned().map(|mut c| {
        let (name, text) = file(language, true);
        for (p, t) in &mut c.files {
            if p == name { *t = text.into(); }
            // Lines of what is run are not those that were written.
            else if language == "typescript" { *t = t.lines().enumerate().map(|(i, l)| l.replace("sink(", &format!("sink.at(\"{p}:{}\")(", i + 1)) + "\n").collect(); }
        }
        c
    }).collect();
    if mine.is_empty() { return vec![]; }
    let d = tempfile::tempdir().unwrap();
    let to = d.path().canonicalize().unwrap();
    let root = &cases::lay_out(&mine, &to, true)[0];
    std::thread::scope(|s| mine.iter().map(|c| s.spawn(move || {
        let mut x = match language {
            "typescript" => { let mut x = Command::new("node"); x.args(["-e", TYPESCRIPT, &std::env::var("APERTURE_TEST_TYPESCRIPT").unwrap(), &c.name]); x }
            "go" => { let mut x = Command::new("go"); x.args(["run", &format!("./{}", c.name)]); x }
            "rust" => { let mut x = Command::new("cargo"); x.args(["run", "-q", "--offline", "-p", &c.name]).env("RUSTFLAGS", "-Awarnings"); x }
            _ => { let mut x = Command::new(std::env::var("PYTHON").unwrap_or_else(|_| "python3".into())); x.args(["-B", "-m", &format!("{}.main", c.name)]); x }
        };
        let o = x.current_dir(root).output().unwrap();
        assert!(o.status.success(), "{}: {}", c.name, String::from_utf8_lossy(&o.stderr));
        let mut at: BTreeMap<String, bool> = BTreeMap::new();
        for l in String::from_utf8_lossy(&o.stdout).lines() {
            let v: Vec<&str> = l.split(' ').collect();
            let ["AT", place, seen] = v[..] else { continue };
            let (f, n) = place.rsplit_once(':').unwrap();
            let f = c.files.iter().map(|f| &f.0).find(|p| f.ends_with(p.as_str())).or_else(|| c.files.iter().map(|f| &f.0).find(|p| p.ends_with(f))).unwrap();
            *at.entry(format!("{}/{f}:{n}", c.name)).or_default() |= seen.eq_ignore_ascii_case("true");
        }
        assert!(!at.is_empty(), "{}: no sink was run", c.name);
        at.into_iter().map(|(p, y)| format!("{}\tflow\t{p}\tsink\t{}", c.name, if y { "yes" } else { "no" })).collect::<Vec<_>>()
    })).collect::<Vec<_>>().into_iter().flat_map(|h| h.join().unwrap()).collect())
}
const TYPESCRIPT: &str = "const [, at, name] = process.argv, ts = require(at), fs = require('fs'), path = require('path')\nfor (const f of fs.readdirSync(name)) if (f.endsWith('.ts')) fs.writeFileSync(path.join(name, f.replace(/ts$/, 'cjs')), ts.transpileModule(fs.readFileSync(path.join(name, f), 'utf8'), { compilerOptions: { module: 'CommonJS', target: 'ES2022' } }).outputText.replace(/require\\(\"(\\.\\/\\w+)\"\\)/g, 'require(\"$1.cjs\")'))\nrequire(path.resolve(name, 'main.cjs'))\n";
