//! Any sequence of edits must leave the same graph as a fresh index.
mod common;
use aperture_engine::Policy;
use aperture_lib::model::*;
use aperture_lib::store_api::*;
use aperture_testkit::Rng;
use common::*;
use std::path::Path;

fn snapshot(a: &aperture_lib::Aperture) -> (Vec<String>, Vec<EdgeRow>) {
    let mut n: Vec<String> = a.stores().graph.nodes(&NodeQuery::default()).unwrap().iter().map(|n| format!("{n:?}")).collect();
    let mut e = a.stores().graph.all_edges().unwrap();
    n.sort();
    e.sort();
    (n, e)
}
fn check(a: &aperture_lib::Aperture, root: &Path, what: &str) {
    let b = open(root);
    let (x, y) = (snapshot(a), snapshot(&b));
    let diff = |a: &[String], b: &[String]| a.iter().filter(|x| !b.contains(x)).take(3).cloned().collect::<Vec<_>>();
    assert!(x.0 == y.0, "{what}: nodes differ\nonly incremental: {:#?}\nonly fresh: {:#?}", diff(&x.0, &y.0), diff(&y.0, &x.0));
    let d = |a: &[EdgeRow], b: &[EdgeRow]| a.iter().filter(|x| !b.contains(x)).take(3).cloned().collect::<Vec<_>>();
    assert!(x.1 == y.1, "{what}: edges differ\nonly incremental: {:#?}\nonly fresh: {:#?}", d(&x.1, &y.1), d(&y.1, &x.1));
    for w in ["f1", "f2", "Klass", "note"] {
        let ids = |a: &aperture_lib::Aperture| { let mut v: Vec<_> = a.stores().text.search(w, &[], 10_000).unwrap().iter().map(|h| h.id).collect(); v.sort(); v };
        assert_eq!(ids(a), ids(&b), "{what}: text search for {w}");
    }
}
fn ts(r: &mut Rng) -> String {
    let mut s = String::new();
    for _ in 0..r.below(4) {
        let m = r.below(6);
        s += &match r.below(6) {
            0 => format!("import {{ f{}, f{} as g }} from './m{m}'\n", r.below(4), r.below(4)), 1 => format!("export * from './m{m}'\n"), 2 => format!("import * as ns from './m{m}'\nns.f{}()\n", r.below(4)),
            3 => format!("export {{ f{} }} from './m{m}'\n", r.below(4)), 4 => format!("import d from './m{m}'\nd()\n"), _ => "import x from 'pkg'\n".into(),
        };
    }
    for _ in 0..r.below(5) {
        let (i, j) = (r.below(4), r.below(4));
        s += &match r.below(15) {
            9 => format!("export interface Shape{i} {{ kind: \"k{j}\"; m{j}(): void }}\nexport type Either{i} = Shape{i} | Shape{j};\n"),
            10 => format!("export function f{i}(x: Either{j}) {{ if (x.kind === \"k{i}\") x.m{i}(); else x.m{j}(); if (!(x instanceof Klass{i})) return; x.m{i}(); }}\n"),
            11 => format!("async function f{i}() {{ const part = new Klass{j}(); return {{ part }}; }}\nexport const w{i} = (x: Awaited<ReturnType<typeof f{j}>>) => x.part.m{i}();\n"),
            12 => format!("const both = [new Klass{i}(), 1] as [Klass{i}, number];\nboth[0].m{j}();\nall{i}(); amb{j}.m{i}();\n"),
            13 => format!("import {{ f{i}, amb{j} }} from 'mod{j}'\nf{i}(); amb{j}.m{i}();\n"),
            14 => format!("const m{i} = {{ m{j}() {{}} }} satisfies Shape{j};\nm{i}.m{j}(); export {{ m{i} }};\n"),
            // What a variable holds decides what a call on it is.
            6 => format!("const v = new Klass{i}()\nv.m{j}()\n"), 7 => format!("export class Holder{i} {{ k: Klass{j} = f{i}(); run() {{ this.k.m{j}() }} }}\n"), 8 => format!("export function f{i}(k: Holder{j}): Klass{i} {{ k.k.m{i}(); return new Klass{j}() }}\nf{i}().m{j}()\n"),
            0 => format!("// note {j}\nexport function f{i}(a) {{ return f{j}(g()) }}\n"), 1 => format!("export class Klass{i} extends Klass{j} {{ m{i}() {{ this.m{j}(); super.m{i}() }} }}\n"), 2 => format!("export default function f{i}() {{ new Klass{j}().m{j}() }}\n"),
            3 => format!("const f{i} = 1\n"), 4 => format!("let z = f{i} + f{j}\n"), _ => format!("function f{i}(b, c) {{ function f{j}() {{}} f{j}() }}\n"),
        };
    }
    s
}
/// What is there for all files, and modules that are only declared.
fn dts(r: &mut Rng) -> String {
    let mut s = String::new();
    for _ in 0..1 + r.below(3) {
        let (i, j) = (r.below(4), r.below(4));
        s += &match r.below(5) {
            0 => format!("declare function all{i}(): void;\n"), 1 => format!("interface Amb{i} {{ m{j}(): void }}\ndeclare const amb{i}: Amb{j};\n"),
            2 => format!("declare module \"mod{i}\" {{ export function f{j}(): void; }}\n"), 3 => format!("declare global {{ function all{i}(): void; interface Amb{j} {{ m{i}(): void }} }}\n"), _ => "export {};\n".into(),
        };
    }
    s
}
fn py(r: &mut Rng) -> String {
    let mut s = String::new();
    for _ in 0..r.below(3) {
        let (i, m) = (r.below(4), r.below(4));
        s += &match r.below(6) {
            0 => format!("from pk.p{m} import f{i}\n"), 1 => format!("import pk.p{m}\npk.p{m}.f{i}()\n"), 2 => format!("from pk.p{m} import *\n"), 3 => format!("from pk import p{m}\np{m}.f{i}()\n"),
            4 => format!("import importlib\nlate = importlib.import_module(\"pk.p{m}\")\nlate.f{i}()\n"), _ => format!("__all__ = [\"f{i}\", \"C{m}\"]\n"),
        };
    }
    for _ in 0..r.below(5) {
        let (i, j) = (r.below(4), r.below(4));
        s += &match r.below(7) {
            0 => format!("def f{i}(): return f{j}()\n"), 1 => format!("class C{i}(C{j}):\n    def m{i}(self): self.m{j}()\n"), 2 => format!("class C{i}(C{j}, C0):\n    def __init__(self):\n        self.part = C{j}()\n        self.run = f{i}\n    def go(self):\n        self.part.m{i}()\n        self.run()\n"),
            3 => format!("def f{i}(x: C{j} | C{i}):\n    if isinstance(x, C{j}): x.m{j}()\n    else: x.m{i}()\n"), 4 => format!("def f{i}() -> tuple[C{j}, int]: return C{j}(), 1\nf{i}()[0].m{j}()\n"),
            5 => format!("with C{i}() as c{j}: c{j}.m{i}()\n"), _ => format!("p{i} = C{j}()\np{i}.m{i}()\n"),
        };
    }
    s
}
fn rs(r: &mut Rng) -> String {
    let mut s = String::new();
    for i in 0..r.below(3) { s += &format!("mod r{};\n", i + r.below(3)); }
    for _ in 0..r.below(4) {
        let (i, j) = (r.below(4), r.below(4));
        s += &match r.below(15) { 13 => format!("use crate::r{j}::T{i};\nfn h{i}() {{ let t = T{i}::new(); t.go(); }}\n"), 14 => format!("pub struct T{i} {{ x: T{j} }}\nimpl T{i} {{ pub fn new() -> Self {{ todo!() }} pub fn go(&self) {{ self.x.go(); }} }}\n"), 11 | 12 => format!("use crate::r{j}::T{i};\npub trait Q{j} {{}}\nimpl Q{j} for T{i} {{}}\n"), 5 => format!("pub use crate::r{j}::*;\n"), 6 => format!("pub use crate::r{j} as m{i};\n"), 7 => format!("use crate::r{j}::m{i}::f{j};\nfn u{i}() {{ f{j}(); crate::r{j}::m{i}::T{i}::new() }}\n"), 8 => format!("mod t{i} {{ use super::*; fn k() {{ f{i}(); super::f{j}() }} }}\n"), 9 => format!("pub enum E{i} {{ A{j}, B }}\n"), 10 => format!("use crate::r{j}::E{i}::*;\nfn v{j}() {{ A{i} }}\n"), 0 => format!("use crate::r{j}::f{i};\n"), 1 => format!("pub fn f{i}() {{ r{j}::f{j}(); f{j}(); T{i}::new() }}\n"), 2 => format!("pub struct T{i};\nimpl T{i} {{ pub fn new() {{ Self::go() }} fn go() {{}} }}\n"), 3 => format!("impl Q{j} for T{i} {{}}\n"), _ => format!("pub trait Q{i} {{}}\n") };
    }
    s
}
fn go(r: &mut Rng, package: &str) -> String {
    let mut s = format!("package {package}\n");
    if r.below(2) == 0 { s += "import \"x.y/z/q\"\nfunc u() { q.F1(); q1.F2() }\n"; }
    for _ in 0..r.below(4) { let (i, j) = (r.below(4), r.below(4)); s += &match r.below(4) { 3 => format!("func New{i}() *T{j} {{ t := New{j}(); t.M(); return &T{j}{{}} }}\n"), 0 => format!("func F{i}() {{ F{j}() }}\n"), 1 => format!("type T{i} struct{{}}\nfunc (t T{j}) M() {{}}\n"), _ => format!("func g{i}(t T{j}) {{ t.M() }}\n") }; }
    s
}

/// What questions are answered from while the stores lag behind.
fn check_memory(a: &aperture_lib::Aperture, root: &Path, what: &str) {
    let b = open(root);
    let all = |g: &CodeGraph| {
        let (mut n, mut e): (Vec<String>, Vec<EdgeRow>) = (g.nodes().map(|n| n.1).map(|n| format!("{n:?}")).collect(), g.edges().map(|e| e.row()).collect());
        n.sort();
        e.sort();
        (n, e)
    };
    assert!(a.loaded().is_some(), "{what}: the graph was reloaded instead of patched");
    assert!(all(&a.code_graph().unwrap()) == all(&b.code_graph().unwrap()), "{what}: the graph in memory differs");
    // Analyses must not notice the different order of rows.
    for m in a.analyses().iter().filter(|m| !m.needs_history && m.id != "similar") {
        let p = serde_json::Map::new();
        let show = |a: &aperture_lib::Aperture| a.analyze(&m.id, &p).map(|r| serde_json::to_string(&r).unwrap()).map_err(|e| e.to_string());
        assert_eq!(show(a), show(&b), "{what}: analysis {}", m.id);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode { Memory, Disk, /// Long-running: patches memory, writes later.
    Resident }
fn run(seed: u64, mode: Mode) {
    let persistent = mode == Mode::Disk;
    let mut r = Rng(seed + 1);
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(root, &[("go.mod", "module x.y/z\n"), ("Cargo.toml", "[package]\nname=\"c\"\n"), ("src/lib.rs", "mod r0;\nmod r1;\nmod r2;\n")]);
    let start = || if persistent { let a = aperture_lib::Aperture::open(root, Default::default()).unwrap(); a.refresh().unwrap(); a } else { open(root) };
    let mut a = start();
    if mode == Mode::Resident { a.stay(); a.warm().unwrap(); }
    for step in 0..if persistent { 6 } else { 12 } {
        let mut log = vec![];
        for _ in 0..1 + r.below(3) {
            let k = r.below(6);
            let (p, body) = match r.below(9) { 5 => (format!("g{}.d.ts", k % 2), dts(&mut r)), 6 => (format!("pk/p{}.py", k % 4), py(&mut r)), 7 => (if k < 3 { "pk/__init__.py".into() } else { format!("p{k}.py") }, py(&mut r)), 0 | 1 | 8 => (format!("m{k}.ts"), ts(&mut r)), 2 => (format!("src/r{}.rs", k % 4), rs(&mut r)), 3 => (format!("q/f{k}.go"), { let name = ["q", "q1"][k % 2]; go(&mut r, name) }), _ => (format!("f{k}.go"), go(&mut r, "p")) };
            let f = root.join(&p);
            // Mostly change a single name in place, as people do.
            if f.exists() && r.below(3) > 0 {
                let mut t = std::fs::read(&f).unwrap();
                let at: Vec<usize> = (1..t.len()).filter(|i| t[*i].is_ascii_digit() && t[*i - 1].is_ascii_alphabetic()).collect();
                if !at.is_empty() {
                    let i = at[r.below(at.len())];
                    t[i] = b'0' + r.below(4) as u8;
                    log.push(format!("edit {p}\n{}", String::from_utf8_lossy(&t)));
                    std::fs::write(&f, t).unwrap();
                    continue;
                }
            }
            if f.exists() && r.below(5) == 0 { log.push(format!("delete {p}")); std::fs::remove_file(f).unwrap(); } else { log.push(format!("write {p}\n{body}")); write(root, &[(&p, &body)]); }
        }
        if persistent && r.below(3) == 0 { drop(a); a = start(); log.push("reopen".into()); }
        a.refresh().unwrap();
        if mode == Mode::Resident {
            check_memory(&a, root, &format!("seed {seed} step {step}\n{}", log.join("\n")));
            if r.below(3) > 0 { continue; }
            a.settle().unwrap();
        }
        check(&a, root, &format!("seed {seed} step {step}\n{}", log.join("\n")));
        assert_eq!(a.refresh().unwrap().changed, 0);
    }
}
#[test]
fn edits_match_a_fresh_index_in_memory() { std::thread::scope(|s| for t in 0..8 { s.spawn(move || for i in 0..25 { run(t * 1000 + i, Mode::Memory) }); }) }
#[test]
fn edits_match_a_fresh_index_on_disk() { std::thread::scope(|s| for t in 0..4 { s.spawn(move || for i in 0..3 { run(90_000 + t * 1000 + i, Mode::Disk) }); }) }

#[test]
fn edits_match_a_fresh_index_when_writing_late() { std::thread::scope(|s| for t in 0..8 { s.spawn(move || for i in 0..12 { run(50_000 + t * 1000 + i, Mode::Resident) }); }) }

/// Describes files the way an indexer would, from a seed: some files only,
/// with links that need no import.
struct Fake;
impl aperture_lib::module_api::ViewProvider for Fake {
    fn view(&self) -> ViewId { ViewId::Scip }
    fn import(&self, bytes: &[u8], source: &dyn Fn(&str) -> Option<(std::sync::Arc<str>, BlobId)>) -> Result<aperture_lib::module_api::ViewImport> {
        let mut r = Rng(bytes[0] as u64 * 256 + bytes[1] as u64 + 1);
        let names: Vec<String> = (0..6).flat_map(|k| [format!("m{k}.ts"), format!("src/r{k}.rs"), format!("q/f{k}.go")]).collect();
        let word = |src: &str, i: usize| src[..i].rfind(|c: char| !c.is_ascii_alphanumeric()).map_or(0, |x| x + 1);
        let defines = |src: &str, a: usize| ["function ", "class ", "fn ", "func ", "struct ", "trait "].iter().any(|k| src[..a].ends_with(k));
        let ends = |src: &str| { let b = src.as_bytes(); (1..b.len()).filter(|i| b[*i].is_ascii_digit() && b[*i - 1].is_ascii_alphabetic()).collect::<Vec<_>>() };
        let known: Vec<String> = names.iter().filter_map(|p| Some((p, source(p)?.0))).flat_map(|(p, src)| ends(&src).into_iter().filter(|i| defines(&src, word(&src, *i))).map(|i| format!("{p}#{}", &src[word(&src, i)..=i])).collect::<Vec<_>>()).collect();
        let mut out = aperture_lib::module_api::ViewImport::default();
        for p in &names {
            let Some((src, blob)) = source(p) else { continue };
            if r.below(3) == 0 { continue; }
            let mut f = IndexedFacts { view: ViewId::Scip, tool: "fake".into(), ..Default::default() };
            let id = |f: &mut IndexedFacts, m: String| f.monikers.iter().position(|x| *x == m).unwrap_or_else(|| { f.monikers.push(m); f.monikers.len() - 1 }) as u32;
            if r.below(3) == 0 { let m = id(&mut f, format!("{p}#")); f.occurrences.push(IndexedOccurrence { moniker: m, span: Span::new(0, src.len()), is_definition: true, kind: RefKind::Read, is_import: false }); }
            for i in ends(&src) {
                let a = word(&src, i);
                let is_definition = defines(&src, a);
                if !is_definition && r.below(3) == 0 { continue; }
                let m = if is_definition { format!("{p}#{}", &src[a..=i]) } else if known.is_empty() || r.below(6) == 0 { format!("{}#", names[r.below(names.len())]) } else { known[r.below(known.len())].clone() };
                let m = id(&mut f, m);
                f.occurrences.push(IndexedOccurrence { moniker: m, span: Span::new(a, i + 1), is_definition, kind: RefKind::Read, is_import: false });
                if is_definition && r.below(2) == 0 && !f.symbols.iter().any(|s| s.moniker == m) {
                    f.symbols.push(IndexedSymbol { moniker: m, name: src[a..=i].into(), kind: SymbolKind::Function, documentation: String::new(), signature: format!("sig {}", src[a..=i].len()), implements: vec![], enclosing: None });
                }
            }
            out.documents.push(IndexedDocument { path: p.clone(), blob, facts: f });
        }
        Ok(out)
    }
}
/// Precise data comes and goes between edits, and follows unchanged code.
#[test]
fn views_match_a_rebuild() {
    let links = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| for t in 0..8 { let links = &links; s.spawn(move || for i in 0..12 {
        let mut r = Rng(3_000 + t * 100 + i);
        let d = tempfile::tempdir().unwrap();
        let root = &d.path().canonicalize().unwrap();
        write(root, &[("go.mod", "module x.y/z\n"), ("src/lib.rs", "mod r0;\nmod r1;\nmod r2;\nmod r3;\n")]);
        for k in 0..5 { let (a, b, c) = (ts(&mut r), rs(&mut r), go(&mut r, "p")); write(root, &[(&format!("m{k}.ts"), &a), (&format!("src/r{k}.rs"), &b), (&format!("q/f{k}.go"), &c)]); }
        let mut m = aperture_lib::modules();
        m.views = vec![std::sync::Arc::new(Fake)];
        let a = aperture_lib::Aperture::with(root, Default::default(), m, aperture_lib::memory_stores(root)).unwrap();
        let resident = r.below(2) == 0;
        if resident { a.stay(); }
        a.refresh().unwrap();
        for step in 0..12 {
            let mut log = vec![];
            for _ in 0..r.below(3) {
                let k = r.below(5);
                let (p, body) = match r.below(3) { 0 => (format!("m{k}.ts"), ts(&mut r)), 1 => (format!("src/r{k}.rs"), rs(&mut r)), _ => (format!("q/f{k}.go"), go(&mut r, "p")) };
                let old = std::fs::read_to_string(root.join(&p)).unwrap_or_default();
                match r.below(6) {
                    0 => { let _ = std::fs::remove_file(root.join(&p)); log.push(format!("delete {p}")); }
                    1 => { write(root, &[(&p, &body)]); log.push(format!("write {p}\n{body}")); }
                    // Shift everything, or add to the end.
                    2 | 3 if !p.ends_with("go") => { write(root, &[(&p, &format!("// é moved\n\n{old}"))]); log.push(format!("shift {p}")); }
                    _ => { let t = format!("{old}{}", body.trim_start_matches("package p\n")); write(root, &[(&p, &t)]); log.push(format!("append {p}\n{t}")); }
                }
            }
            if r.below(3) > 0 { a.refresh().unwrap(); }
            if r.below(3) == 0 { let s = [r.below(200) as u8, r.below(200) as u8]; a.import_view(ViewId::Scip, &s, None, "").unwrap(); log.push(format!("import {s:?}")); }
            a.refresh().unwrap();
            if resident { a.code_graph().unwrap(); if r.below(3) > 0 { continue; } a.settle().unwrap(); }
            let x = snapshot(&a);
            links.fetch_add(x.1.iter().filter(|e| e.view == ViewId::Scip && e.confidence != Confidence::Exact).count(), std::sync::atomic::Ordering::Relaxed);
            a.rebuild().unwrap();
            let y = snapshot(&a);
            let what = format!("seed {t}/{i} step {step}\n{}", log.join("\n"));
            let n = |a: &[String], b: &[String]| a.iter().filter(|x| !b.contains(x)).take(3).cloned().collect::<Vec<_>>();
            assert!(x.0 == y.0, "{what}: nodes differ\nonly incremental: {:#?}\nonly fresh: {:#?}", n(&x.0, &y.0), n(&y.0, &x.0));
            let e = |a: &[EdgeRow], b: &[EdgeRow]| a.iter().filter(|x| !b.contains(x)).take(3).cloned().collect::<Vec<_>>();
            assert!(x.1 == y.1, "{what}: edges differ\nonly incremental: {:#?}\nonly fresh: {:#?}", e(&x.1, &y.1), e(&y.1, &x.1));
        }
    } ); });
    assert!(links.into_inner() > 500, "too few carried links to mean anything");
}

/// Always asks the watcher, however small the project, and counts its answers.
struct Eager(aperture_watch::FileWatcher, std::sync::Arc<std::sync::atomic::AtomicUsize>);
impl aperture_lib::module_api::Watcher for Eager {
    fn changes(&self) -> Option<Vec<String>> { let c = self.0.changes(); if c.is_some() { self.1.fetch_add(1, std::sync::atomic::Ordering::Relaxed); } c }
    fn beats(&self, _: std::time::Duration) -> bool { true }
}
#[test]
fn a_watched_project_is_never_behind() {
    std::thread::scope(|s| for t in 0..4 { s.spawn(move || {
        let mut r = Rng(700 + t);
        let d = tempfile::tempdir().unwrap();
        let root = &d.path().canonicalize().unwrap();
        std::fs::create_dir(root.join(".aperture")).unwrap();
        write(root, &[("a/b/m0.ts", "export function f0() {}\n"), (".gitignore", "skip\n")]);
        let a = open(root);
        let sure = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        a.watch(std::sync::Arc::new(Eager(aperture_watch::FileWatcher::start(root, &root.join(".aperture"), &Default::default()).unwrap(), sure.clone())));
        a.refresh().unwrap();
        let dirs = ["", "a/", "a/b/", "c/", "c/d/", "skip/", "node_modules/x/"];
        for step in 0..60 {
            let mut log = vec![];
            for _ in 0..1 + r.below(3) {
                let (x, y) = (dirs[r.below(dirs.len())], dirs[r.below(dirs.len())]);
                match r.below(10) {
                    0..=4 => { let p = format!("{x}m{}.ts", r.below(4)); write(root, &[(&p, &ts(&mut r))]); log.push(format!("write {p}")); }
                    5 => { let p = format!("{x}m{}.ts", r.below(4)); log.push(format!("remove {p} {:?}", std::fs::remove_file(root.join(&p)).is_ok())); }
                    6 => { log.push(format!("remove dir {x} {:?}", !x.is_empty() && std::fs::remove_dir_all(root.join(x)).is_ok())); }
                    7 => { log.push(format!("rename {x} to {y} {:?}", !x.is_empty() && !y.is_empty() && std::fs::rename(root.join(x), root.join(y)).is_ok())); }
                    8 => { let p = format!("{x}.gitignore"); let g = ["m1.ts\n", "", "skip\n", "d/\n!m2.ts\n"][r.below(4)]; write(root, &[(&p, g)]); log.push(format!("write {p} {g:?}")); }
                    // The same size, and soon enough for the same time stamp.
                    _ => for k in 0..3 { write(root, &[("same.ts", &format!("export function f{k}() {{}}\n"))]); a.refresh().unwrap(); },
                }
            }
            a.refresh().unwrap();
            check(&a, root, &format!("seed {t} step {step}: {log:?}"));
        }
        let n = sure.load(std::sync::atomic::Ordering::Relaxed);
        assert!(n > 40, "the watcher answered only {n} times");
    }); });
}

/// `impl Trait for Type` belongs to its own file but starts at the type.
#[test]
fn an_impl_for_a_type_of_another_file() {
    for resident in [false, true] {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        write(root, &[("Cargo.toml", "[package]\nname=\"c\"\n"), ("src/lib.rs", "mod a;\nmod b;\n"), ("src/a.rs", "pub struct T;\n"), ("src/b.rs", "use crate::a::T;\npub trait Q {}\nimpl Q for T {}\n")]);
        let a = aperture_lib::Aperture::open(root, Default::default()).unwrap();
        a.refresh().unwrap();
        if resident { a.stay(); a.warm().unwrap(); }
        for step in 0..4 {
            write(root, &[("src/b.rs", &format!("{}use crate::a::T;\npub trait Q {{}}\n{}", "\n".repeat(step), if step == 2 { "" } else { "impl Q for T {}\n" }))]);
            a.refresh().unwrap();
            if resident { check_memory(&a, root, &format!("step {step}")); a.settle().unwrap(); }
            check(&a, root, &format!("resident {resident} step {step}"));
            let n = a.stores().graph.all_edges().unwrap().iter().filter(|e| e.kind == EdgeKind::Implements).count();
            assert_eq!(n, (step != 2) as usize);
        }
    }
}

/// A changed base class matters to files that never mention it.
#[test]
fn a_new_ancestor_moves_inherited_calls() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), &[
        ("a.ts", "export class Old { m() {} }\nexport class New { m() {} }\n"),
        ("b.ts", "import { Old, New } from './a'\nexport class Mid extends Old {}\n"),
        ("c.ts", "import { Mid } from './b'\nexport class Low extends Mid { go() { this.m() } }\n"),
        ("d.ts", "import { Low } from './c'\nexport class Leaf extends Low { run() { this.m() } }\n"),
    ]);
    let a = open(d.path());
    let calls = |t: &str| { let mut v: Vec<String> = a.refs(t, Policy::Best, &[EdgeKind::Calls], 10).unwrap().references.iter().map(|r| r.path.clone()).collect(); v.sort(); v };
    assert_eq!((calls("Old.m"), calls("New.m")), (vec!["c.ts".into(), "d.ts".into()], vec![]));
    write(d.path(), &[("b.ts", "import { Old, New } from './a'\nexport class Mid extends New {}\n")]);
    a.refresh().unwrap();
    assert_eq!((calls("Old.m"), calls("New.m")), (vec![], vec!["c.ts".into(), "d.ts".into()]));
    check(&a, d.path(), "ancestor");
}

/// `#[path]` decides whose child a file is, and may change on its own.
#[test]
fn a_module_given_another_parent() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), &[
        ("Cargo.toml", "[package]\nname=\"x\"\n"), ("src/lib.rs", "mod one;\nmod two;\n"),
        ("src/one.rs", "fn helper() {}\n#[path = \"t.rs\"]\nmod tests;\n"), ("src/two.rs", "fn helper() {}\n"),
        ("src/t.rs", "use super::*;\nmod deep;\nfn t() { helper(); deep::d() }\n"), ("src/deep.rs", "pub fn d() { super::t() }\n"),
    ]);
    let a = open(d.path());
    let uses = |t: &str| a.refs(t, Policy::Best, &[EdgeKind::Calls], 10).unwrap().references.iter().map(|r| r.path.clone()).collect::<Vec<_>>();
    assert_eq!((uses("src/one.rs#helper"), uses("src/two.rs#helper")), (vec!["src/t.rs".to_string()], vec![]));
    assert_eq!((uses("d"), uses("t")), (vec!["src/t.rs".into()], vec!["src/deep.rs".into()]));
    write(d.path(), &[("src/one.rs", "fn helper() {}\n"), ("src/two.rs", "fn helper() {}\n#[path = \"t.rs\"]\nmod tests;\n")]);
    a.refresh().unwrap();
    assert_eq!((uses("src/one.rs#helper"), uses("src/two.rs#helper")), (vec![], vec!["src/t.rs".to_string()]));
    check(&a, d.path(), "reparented");
}

/// `api` is an alias of a type chosen two files away, and the file using it
/// mentions neither the type's name nor the file that changed.
#[test]
fn a_path_that_leads_elsewhere() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), &[
        ("Cargo.toml", "[package]\nname=\"x\"\n"), ("src/lib.rs", "mod x;\nmod y;\nmod mid;\nmod user;\npub use mid::Kind as api;\n"),
        ("src/x.rs", "pub enum Kind { One, Two }\n"), ("src/y.rs", "pub enum Kind { One, Two }\n"),
        ("src/mid.rs", "pub use crate::x::Kind;\n"), ("src/user.rs", "use crate::api::*;\nfn f() { take(One) }\n"),
    ]);
    let a = open(d.path());
    let uses = |t: &str| a.refs(t, Policy::Best, &[], 10).unwrap().references.iter().map(|r| r.path.clone()).filter(|p| p == "src/user.rs").count();
    assert_eq!((uses("src/x.rs#One"), uses("src/y.rs#One")), (1, 0));
    write(d.path(), &[("src/mid.rs", "pub use crate::y::Kind;\n")]);
    a.refresh().unwrap();
    assert_eq!((uses("src/x.rs#One"), uses("src/y.rs#One")), (0, 1));
    check(&a, d.path(), "led elsewhere");
}

/// A newer Aperture may read the same files differently, and must not keep
/// what an older one saw in them.
#[test]
fn a_new_version_of_a_module_reads_every_file_again() {
    use aperture_lib::{Aperture, module_api::*};
    struct Says(u32);
    impl SyntaxAnalysis for Says {
        fn id(&self) -> &'static str { "says" }
        fn version(&self) -> u32 { self.0 }
        fn visit(&self, _: &str, _: &tree_sitter::Tree, _: &Vocabulary, _: &Limits, f: &mut FileFacts) { for d in &mut f.defs { d.metrics.push(("says".into(), self.0 as f64)); } }
    }
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("a.ts"), "export function f() { return 1; }\n").unwrap();
    // Old enough that its size and time are trusted.
    std::fs::File::open(d.path().join("a.ts")).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3600)).unwrap();
    for v in [1, 2] {
        let mut m = aperture_lib::modules();
        m.syntax.push(std::sync::Arc::new(Says(v)));
        let ap = Aperture::with(d.path(), Default::default(), m, aperture_lib::stores(d.path(), &Default::default()).unwrap()).unwrap();
        ap.refresh().unwrap();
        let all = ap.stores().graph.nodes(&NodeQuery::default()).unwrap();
        let f = all.iter().find(|n| n.name == "f").unwrap();
        assert!(f.attrs.contains(&format!("\"says\":{v}")), "{v}: {}", f.attrs);
    }
}

/// What another version of the program read goes; what is of use stays.
#[test]
fn superseded_facts_are_dropped() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("a.ts"), "export function f() { return 1 }\n").unwrap();
    let a = open(d.path());
    let f = &a.stores().facts;
    let old = FactKey { blob: BlobId([7; 20]), extractor: 0x1234_0000_0000_0001 };
    f.put_many(&[(old, b"old".to_vec())]).unwrap();
    // As long as the readers are the same, nothing is looked through.
    a.rebuild().unwrap();
    assert!(f.get_many(&[old]).unwrap()[0].is_some());
    f.set_meta(&[("readers", b"others")]).unwrap();
    a.rebuild().unwrap();
    assert!(f.get_many(&[old]).unwrap()[0].is_none());
    assert_eq!(a.rebuild().unwrap().parsed, 0, "what this one read is still there");
}

/// A line that is left out so that the others are understood is still an error.
#[test]
fn a_broken_first_line_is_told() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), &[("a.ts", "function half(a: {\nexport function whole() { return 1 }\n")]);
    let a = open(d.path());
    let all = a.stores().graph.nodes(&NodeQuery::default()).unwrap();
    assert!(all.iter().any(|n| n.name == "whole"), "{all:#?}");
    let f = all.iter().find(|n| n.path == "a.ts" && n.kind == NodeKind::File).unwrap();
    assert!(f.attrs.contains("parse_errors"), "{}", f.attrs);
}
/// The cache may have lost what linking needs, or have it only in the form
/// of another version: then a later process reads the files again.
#[test]
fn an_index_goes_on_without_its_cache() {
    let d = tempfile::tempdir().unwrap();
    let write = |p: &str, s: &str| std::fs::write(d.path().join(p), s).unwrap();
    write("a.ts", "export class Klass1 { m1() {} }\nexport function f1() {}\n");
    write("b.ts", "import { f1, Klass1 } from './a'\nexport function f2() { f1(); new Klass1().m1() }\n");
    let again = || aperture_lib::Aperture::open(d.path(), Default::default()).unwrap();
    again().refresh().unwrap();
    assert!(again().stores().facts.retain(&|_| false).unwrap() > 0);
    write("c.ts", "import { f2 } from './b'\nf2()\n");
    let a = again();
    a.refresh().unwrap();
    check(&a, d.path(), "without the cache");
}
