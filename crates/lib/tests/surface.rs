//! What packages make public, and what a change takes from their users.
mod common;
use aperture_lib::Aperture;
use aperture_lib::model::*;
use common::*;
use serde_json::json;
use std::path::Path;

fn public(a: &Aperture) -> Vec<String> { asked(a, "find symbols s where s.public show s.file, s.qname") }
fn asked(a: &Aperture, q: &str) -> Vec<String> {
    let r = a.analyze("ask", json!({ "query": q, "limit": 1000 }).as_object().unwrap()).unwrap();
    let Shape::Table { rows, .. } = r.shape else { panic!() };
    let mut v: Vec<String> = rows.iter().map(|r| r.iter().map(|c| c.as_str().map_or(c.to_string(), String::from)).collect::<Vec<_>>().join(" ")).collect();
    v.sort();
    v
}
fn api(a: &Aperture) -> (Vec<(String, Severity, String)>, Vec<String>) {
    let r = a.analyze("api-changes", &Default::default()).unwrap();
    let Shape::Findings { items } = r.shape else { panic!() };
    (items.into_iter().map(|i| (i.rule, i.severity, i.message)).collect(), r.notes)
}
fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, Aperture) {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), files);
    let a = open(d.path());
    (d, a)
}

#[test]
fn typescript_through_the_doors_of_a_package() {
    let (_d, a) = project(&[
        ("package.json", r#"{"name":"p","exports":{".":{"types":"./dist/index.d.ts","default":"./dist/index.js"},"./more/*":"./src/more/*.ts"}}"#),
        ("src/index.ts", "export { a as first } from './a';\nexport * from './b';\nexport * as deep from './c';\nexport default function start() {}\nexport class K { #x = 1; private y = 2; z = 3; private m() {} n() {} }\n"),
        ("src/a.ts", "export function a() {}\nexport function hidden() {}\n"),
        ("src/b.ts", "export const b = 1;\nexport default 5;\nfunction own() {}\n"),
        ("src/c.ts", "import { b } from './b';\nexport function c() { return b; }\nexport * from './index';\n"),
        ("src/more/one.ts", "export interface One { x: number; at: { y: number } }\n"),
        ("src/more/one.test.ts", "export function t() {}\n"),
    ]);
    assert_eq!(public(&a), ["src/a.ts a", "src/b.ts b", "src/c.ts c", "src/index.ts K", "src/index.ts K.n", "src/index.ts K.z", "src/index.ts start", "src/more/one.ts One", "src/more/one.ts One.at", "src/more/one.ts One.at.y", "src/more/one.ts One.x"]);
}

#[test]
fn rust_through_modules_and_traits() {
    let (_d, a) = project(&[
        ("Cargo.toml", "[package]\nname = \"p\"\n"),
        ("src/lib.rs", "pub mod open;\nmod shut;\npub use shut::Given;\npub use kind::*;\nmod kind { pub enum Kind { A } pub(crate) fn no() {} }\n"),
        ("src/open.rs", "pub fn f() {}\nfn g() {}\npub use crate::*;\n"),
        ("src/shut.rs", "pub struct Given { pub a: u8, b: u8 }\npub struct Kept;\nimpl Given { pub fn m(&self) {} fn n(&self) {} }\nimpl Kept { pub fn m(&self) {} }\ntrait Own { fn o(&self); }\nimpl Own for Given { fn o(&self) {} }\n"),
    ]);
    let v = public(&a);
    for x in ["src/open.rs f", "src/shut.rs Given", "src/shut.rs Given.a", "src/shut.rs Given.m", "src/lib.rs kind.Kind"] { assert!(v.contains(&x.to_string()), "{x} in {v:?}"); }
    for x in ["Kept", "Given.b", "Given.n", "Given.o", "open.rs g", "kind.no"] { assert!(!v.iter().any(|y| y.ends_with(x)), "{x} in {v:?}"); }
}

#[test]
fn go_and_python_by_their_own_rules() {
    let (_d, a) = project(&[
        ("go/go.mod", "module example.com/p\n"),
        ("go/a.go", "package p\n\ntype T struct { X, y int }\n\nfunc (t T) M() {}\nfunc (t T) n() {}\nfunc F() {}\n"),
        ("go/internal/i.go", "package internal\n\nfunc Inner() {}\n"),
        ("go/cmd/main.go", "package main\n\nfunc Tool() {}\n"),
        ("py/pyproject.toml", "[project]\nname = \"q\"\n"),
        ("py/q/__init__.py", "from ._impl import given\n__all__ = 'given', 'here'\ndef here(): pass\ndef unlisted(): pass\n"),
        ("py/q/_impl.py", "def given(): pass\ndef kept(): pass\n"),
        ("py/q/plain.py", "class C:\n    def m(self): pass\n    def _n(self): pass\ndef _p(): pass\n"),
        ("py/setup_helper.py", "def aside(): pass\n"),
    ]);
    assert_eq!(public(&a), ["go/a.go F", "go/a.go T", "go/a.go T.M", "go/a.go T.X", "py/q/__init__.py here", "py/q/_impl.py given", "py/q/plain.py C", "py/q/plain.py C.m"]);
}

/// Nobody says where others enter: that is not the same as "not public".
#[test]
fn unknown_without_an_entry() {
    let (_d, a) = project(&[("a.ts", "export function shown() {}\nfunction own() {}\n")]);
    assert_eq!(asked(&a, "find functions f show f.name, f.public"), ["own false no".to_string(), "shown unknown no".into()].map(|x| x.replace(" no", "")), "{:?}", asked(&a, "find functions f show f.name, f.public"));
}

/// Modules that pass each other on have names without end.
#[test]
fn modules_that_pass_each_other_on() {
    let n = 14;
    let all: String = (0..n).map(|i| format!("pub mod m{i};\n")).collect();
    let each: Vec<(String, String)> = (0..n).map(|i| (format!("src/m{i}.rs"), format!("{}pub fn f{i}() {{}}\n", (0..n).filter(|j| *j != i).map(|j| format!("pub use crate::m{j};\n")).collect::<String>()))).collect();
    let mut files = vec![("Cargo.toml", "[package]\nname = \"p\"\n"), ("src/lib.rs", all.as_str())];
    files.extend(each.iter().map(|(p, t)| (p.as_str(), t.as_str())));
    let (_d, a) = project(&files);
    assert_eq!(asked(&a, "find functions f where f.public show f.name").len(), n);
}

fn changed(root: &Path, before: &[(&str, &str)], after: &[(&str, &str)], gone: &[&str]) -> Aperture {
    write(root, before);
    git(root, &["init", "-q"]);
    commit(root, "start");
    write(root, after);
    for g in gone { std::fs::remove_file(root.join(g)).unwrap(); }
    open(root)
}
const PACKAGE: (&str, &str) = ("package.json", r#"{"name":"p","exports":{".":"./src/index.ts","./side":"./src/side.ts"}}"#);

#[test]
fn code_that_moves_behind_its_name_is_no_change() {
    let d = tempfile::tempdir().unwrap();
    let a = changed(d.path(), &[
        PACKAGE, ("src/index.ts", "export * from './a';\nexport { b } from './b';\n"), ("src/side.ts", "export const s = 1;\n"),
        ("src/a.ts", "export function a(x: number) {\n  return x + 1;\n}\nexport interface I { v: number }\n"), ("src/b.ts", "export function b({ v }: { v: number }) {\n  return v;\n}\n"),
    ], &[
        ("src/index.ts", "export { a, I } from './deep/new';\nexport { renamed as b } from './deep/new';\n"), ("src/side.ts", "export const s = 2;\n"),
        ("src/deep/new.ts", "export interface I { v: number }\nexport function a(x: number) {\n  return 1 + x;\n}\nexport function renamed(o: { v: number }) {\n  return o.v;\n}\n"),
    ], &["src/a.ts", "src/b.ts"]);
    let v: Vec<_> = api(&a).0.into_iter().filter(|x| x.1 != Severity::Note).collect();
    // `b` is another function's name now, but takes and gives the same.
    assert!(v.iter().all(|x| x.1 != Severity::Error), "{v:?}");
    assert!(!v.iter().any(|x| x.2.starts_with("a ") || x.2.starts_with("I ")), "{v:?}");
}

#[test]
fn what_users_can_no_longer_do() {
    let d = tempfile::tempdir().unwrap();
    let a = changed(d.path(), &[
        PACKAGE, ("src/index.ts", "export * from './a';\nexport { inner } from './in';\n"), ("src/side.ts", "export const s = 1;\nexport const t = 1;\n"),
        ("src/in.ts", "export function inner() {}\nexport function near() {}\n"),
        ("src/a.ts", "export function gone() {}\nexport function wider(x: number) {}\nexport function harder(x: number) {}\nexport function used(x: number) {}\nexport class C { m() {} }\n"),
        ("src/user.ts", "import { used } from './a';\nimport { near } from './in';\nused(1);\nnear();\n"),
    ], &[
        ("package.json", r#"{"name":"p","exports":{".":"./src/index.ts"}}"#), ("src/index.ts", "export * from './a';\n"),
        ("src/in.ts", "export function inner() {}\n"),
        ("src/a.ts", "export function wider(x: number, y?: number) {}\nexport function harder(x: number, y: number) {}\nexport function used(x: number, y: number) {}\n"),
    ], &[]);
    let (v, notes) = api(&a);
    let of = |name: &str| v.iter().filter(|x| x.2.contains(name)).map(|x| (x.0.as_str(), x.1)).collect::<Vec<_>>();
    assert_eq!(of("function gone"), [("api-removed", Severity::Error)], "{v:?}");
    // Its class says it for the method.
    assert_eq!(of("class C"), [("api-removed", Severity::Error)]);
    assert!(of("C.m").is_empty(), "{v:?}");
    // Still there, but nobody can get at it.
    assert_eq!(of("function inner"), [("api-removed", Severity::Error)]);
    assert_eq!(of("wider"), [("api-signature", Severity::Note)]);
    assert_eq!(of("harder"), [("api-signature", Severity::Warning)]);
    assert_eq!(of("used changed"), [("api-signature", Severity::Error)]);
    // No package offered it, but it is still asked for.
    assert_eq!(of("function near"), [("api-removed", Severity::Error)]);
    assert_eq!(of("`p/side`"), [("api-closed", Severity::Error)]);
    assert!(notes.iter().all(|n| !n.contains("nknown")), "{notes:?}");
}

#[test]
fn a_package_of_our_own_and_none_at_all() {
    let d = tempfile::tempdir().unwrap();
    let own = r#"{"name":"p","private":true,"exports":{".":"./src/index.ts"}}"#;
    let a = changed(d.path(), &[("package.json", own), ("src/index.ts", "export function x() {}\nexport function y() {}\n")], &[("src/index.ts", "export function y() {}\n")], &[]);
    let v = api(&a).0;
    assert_eq!(v.iter().map(|x| x.1).collect::<Vec<_>>(), [Severity::Note], "{v:?}");
    let d = tempfile::tempdir().unwrap();
    let a = changed(d.path(), &[("a.ts", "export function x() {}\nexport function y() {}\n"), ("b.ts", "import { x } from './a';\nx();\n")], &[("a.ts", "export const z = 1;\n")], &[]);
    let (v, notes) = api(&a);
    assert!(v.len() == 1 && v[0].2.contains("function x was removed") && v[0].2.contains("b.ts"), "{v:?}");
    assert!(notes.iter().any(|n| n.contains("unknown")), "{notes:?}");
}

/// What only a string, a `global` or a path says is a use as well.
#[test]
fn uses_that_are_easily_missed() {
    let (_d, a) = project(&[
        ("a.py", "from typing import Annotated, List, Literal, Type\nimport b\nclass Cart: pass\nclass Plain: pass\nclass Word: pass\nclass Deep: pass\nLater = Type['Deep']\n_kept = None\ndef f(x: List['Cart'], y: Literal['Word'], z: 'b.Far | None', w: Annotated[int, 'Plain']): pass\ndef g():\n    global _kept\n    if _kept is None:\n        _kept = 1\n    return _kept\n"),
        ("b.py", "class Far: pass\n"),
        ("Cargo.toml", "[package]\nname = \"p\"\n"),
        ("src/lib.rs", "mod project;\nfn run() { let project = 1; project::diff(project); }\n"),
        ("src/project.rs", "pub(crate) fn diff(x: u8) {}\npub(crate) fn other(x: u8) {}\n"),
    ]);
    let of = |n: &str| asked(&a, &format!("find anything u where u uses \"{n}\" show u.name"));
    assert_eq!((of("Cart"), of("Plain"), of("Word"), of("Far"), of("diff"), of("other")), (vec!["f".to_string()], vec![], vec![], vec!["f".into()], vec!["run".into()], vec![]));
    assert_eq!((of("_kept"), of("Deep").len()), (vec!["g".to_string()], 1));
}

/// From a commit of Flask, which removed overrides that only noted the access.
#[test]
fn what_a_type_still_inherits_is_not_removed() {
    let d = tempfile::tempdir().unwrap();
    let a = changed(d.path(), &[
        ("pyproject.toml", "[project]\nname = \"p\"\n"), ("src/p/__init__.py", ""),
        ("src/p/sessions.py", "from collections import OrderedDict\nclass Mixin:\n    accessed = True\n    def close(self, now): pass\n    def near(self): pass\nclass Session(OrderedDict, Mixin):\n    accessed = False\n    def get(self, key, default=None):\n        self.accessed = True\n        return super().get(key, default)\n    def close(self): pass\n    def near(self): pass\n    def mine(self): pass\nclass Plain:\n    def mine(self): pass\n"),
    ], &[
        ("src/p/sessions.py", "from collections import OrderedDict\nclass Mixin:\n    accessed = True\n    def close(self, now): pass\n    def near(self): pass\nclass Session(OrderedDict, Mixin):\n    pass\nclass Plain:\n    pass\n"),
    ], &[]);
    let v = api(&a).0;
    let of = |name: &str| v.iter().filter(|x| x.2.contains(name)).map(|x| (x.0.as_str(), x.1)).collect::<Vec<_>>();
    assert!(of("Session.accessed").is_empty() && of("Session.get").is_empty() && of("Session.near").is_empty(), "{v:?}");
    // The one it inherits asks for more.
    assert_eq!(of("Session.close"), [("api-signature", Severity::Warning)], "{v:?}");
    // `OrderedDict` might have it, for all that can be told here.
    assert_eq!(of("Session.mine"), [("api-removed", Severity::Warning)], "{v:?}");
    assert_eq!(of("Plain.mine"), [("api-removed", Severity::Error)], "{v:?}");
}

/// Go calls the empty interface `any`: another spelling is no other type.
#[test]
fn another_spelling_of_a_type_is_no_change() {
    let d = tempfile::tempdir().unwrap();
    let a = changed(d.path(), &[("go.mod", "module example.com/p\n"), ("p.go", "package p\n\nfunc Print(v interface{}) map[string]interface{} { return nil }\nfunc Wide(v interface{}) {}\n")],
        &[("p.go", "package p\n\nfunc Print(v any) map[string]any { return nil }\nfunc Wide(v string) {}\n")], &[]);
    let v = api(&a).0;
    assert!(v.len() == 1 && v[0].2.starts_with("Wide"), "{v:?}");
}

#[test]
fn what_a_python_module_still_answers_for() {
    let (d, _) = project(&[("pyproject.toml", "[project]\nname = \"p\"\n"), ("src/p/__init__.py", "def f(x: int) -> int:\n    return x\ndef old():\n    return 1\ndef lost():\n    return 2\n")]);
    git(d.path(), &["init", "-q", "-b", "main"]);
    commit(d.path(), "one");
    let now = |text: &str| { write(d.path(), &[("src/p/__init__.py", text)]); api(&open(d.path())).0 };
    // What a type checker reads is nothing to callers.
    let v = now("from typing import overload\n@overload\ndef f(x: int) -> int: ...\n@overload\ndef f(x: str) -> str: ...\ndef f(x):\n    return x\ndef old():\n    return 1\ndef lost():\n    return 2\n");
    assert!(v.is_empty(), "{v:?}");
    let v = now("def f(x: int) -> int:\n    return x\ndef __getattr__(name):\n    if name == 'old':\n        return f\n    raise AttributeError(name)\n");
    assert!(matches!(&v[..], [(_, Severity::Error, m)] if m.contains("lost was removed")), "{v:?}");
    // Which names this one knows is only seen when it runs.
    let v = now("def f(x: int) -> int:\n    return x\ndef __getattr__(name):\n    return find(name)\n");
    assert!(v.len() == 2 && v.iter().all(|x| x.1 == Severity::Warning && x.2.contains("answers for any name")), "{v:?}");
    // Nothing of before is left, but there is something.
    let v = now("def other():\n    return 1\n");
    assert!(v.len() == 3 && v.iter().all(|x| x.0 == "api-removed"), "{v:?}");
}
