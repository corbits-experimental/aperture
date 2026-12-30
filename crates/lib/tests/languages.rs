//! Definitions, links and references across files, per language.
mod common;
use aperture_lib::engine::*;
use aperture_lib::model::*;
use aperture_lib::store_api::Direction;
use common::*;

fn refs(a: &aperture_lib::Aperture, t: &str) -> Vec<String> {
    let mut v: Vec<String> = a.refs(t, Policy::Best, &[], 1000).unwrap_or_else(|e| panic!("{t}: {e}")).references.iter().map(|r| format!("{}:{} {}{}", r.path, r.line, r.kind.as_str(), if r.import { " import" } else { "" })).collect();
    v.dedup();
    v
}
fn deps(a: &aperture_lib::Aperture, p: &str) -> Vec<String> {
    a.dependencies(p, Direction::Out, 1, None).unwrap().iter().map(|d| format!("{} {} {}", d.to, d.mechanism, d.names.join(","))).collect()
}
fn names(v: &[OutlineItem]) -> Vec<String> {
    v.iter().flat_map(|i| { let mut o = vec![format!("{} {}", i.symbol.kind, i.symbol.qualified_name)]; o.extend(names(&i.children)); o }).collect()
}
fn goto(a: &aperture_lib::Aperture, p: &str, l: u32, c: u32) -> Vec<String> { a.goto(p, l, Some(c)).unwrap().iter().map(|n| format!("{}#{}", n.path, n.qname)).collect() }

#[test]
fn typescript() {
    let (_d, a) = project(&[
        ("tsconfig.json", "{ // comment\n \"compilerOptions\": { \"baseUrl\": \".\", \"paths\": { \"@lib/*\": [\"src/lib/*\"] } }, }"),
        ("package.json", "{\"dependencies\":{\"react\":\"1\"}}"),
        ("src/lib/shapes.ts", "/** A shape. */\nexport interface Shape { area(): number }\nexport abstract class Base implements Shape {\n  abstract area(): number\n  describe() { return `area ${this.area()}` }\n}\nexport class Square extends Base {\n  constructor(private side: number) { super() }\n  area() { return this.side ** 2 }\n}\nexport default function make(n: number) { return new Square(n) }\nexport const helper = (x: number) => x + 1\n"),
        ("src/lib/index.ts", "export * from './shapes'\nexport { default as make, helper as aid } from './shapes.js'\n"),
        ("src/main.ts", "import { Square, make, aid } from '@lib/index'\nimport type { Shape } from '@lib/shapes'\nimport * as all from './lib/shapes'\nimport React from 'react'\nexport function run(s: Shape) {\n  const helper = 1 // hides nothing imported\n  aid(helper)\n  all.helper(2)\n  return new Square(3).describe() + make(4)\n}\nconst lazy = () => import('./lib/shapes')\nfunction unusedOne() {}\n"),
        ("src/old.js", "const { helper } = require('./lib/shapes')\nmodule.exports = { go: () => helper(1) }\n"),
    ]);
    assert_eq!(deps(&a, "src/lib/index.ts"), ["src/lib/shapes.ts re-export *", "src/lib/shapes.ts re-export default,helper"]);
    let d = deps(&a, "src/main.ts");
    for w in ["src/lib/index.ts static Square,make,aid", "src/lib/shapes.ts type-only Shape", "src/lib/shapes.ts static *", "npm:react static default", "src/lib/shapes.ts dynamic "] { assert!(d.iter().any(|x| x == w), "{w} not in {d:?}"); }
    assert!(deps(&a, "src/old.js")[0].starts_with("src/lib/shapes.ts require"));
    let r = refs(&a, "src/lib/shapes.ts#helper");
    for w in ["src/main.ts:7 CALLS", "src/main.ts:8 CALLS", "src/old.js:2 CALLS", "src/lib/index.ts:2 REFERENCES import"] { assert!(r.iter().any(|x| x == w), "{w} not in {r:?}"); }
    assert!(refs(&a, "make").contains(&"src/main.ts:9 CALLS".to_string()), "{:?}", refs(&a, "make"));
    assert!(refs(&a, "Square").contains(&"src/main.ts:9 CALLS".to_string()));
    assert!(refs(&a, "Base").contains(&"src/lib/shapes.ts:7 EXTENDS".to_string()));
    assert!(refs(&a, "Shape").iter().any(|r| r.ends_with("IMPLEMENTS")) && refs(&a, "Shape").contains(&"src/main.ts:5 HAS_TYPE".to_string()));
    assert_eq!(refs(&a, "Base.area"), ["src/lib/shapes.ts:5 CALLS"]);
    assert_eq!(goto(&a, "src/main.ts", 7, 3), ["src/lib/shapes.ts#helper"]);
    assert_eq!(goto(&a, "src/main.ts", 1, 10), ["src/lib/shapes.ts#Square"]);
    let o = names(&a.outline("src/lib/shapes.ts").unwrap());
    for w in ["interface Shape", "class Square", "constructor Square.constructor", "method Square.area", "function make", "function helper"] { assert!(o.iter().any(|x| x == w), "{w} not in {o:?}"); }
    assert_eq!(a.select("Shape").unwrap().text, "A shape.");
}

/// What CommonJS exports, however it is written, is exported, and leads back to
/// what it is.
#[test]
fn commonjs() {
    let (_d, a) = project(&[
        ("a.js", "class Cart { add() {} static make() { return new Cart() } }\nfunction inner() {}\nmodule.exports = Cart\n"),
        ("list.js", "function one() {}\nfunction two() {}\nfunction hidden() {}\nmodule.exports = { one, second: two, go: () => one(), run() { inside() } }\nfunction inside() {}\n"),
        ("each.js", "exports.load = function () {}\nfunction save() {}\nmodule.exports.save = save\nexports.LIMIT = 5\nfunction no() { exports = {} }\n"),
        ("anon.js", "module.exports = function () {}\n"),
        ("named.js", "module.exports = class Shop { open() {} }\n"),
        ("index.js", "module.exports = { Cart: require('./a'), ...require('./list') }\nif (x) { module.exports.anon = require('./anon') }\n"),
        ("pass.js", "module.exports = require('./list')\n"),
        ("main.js", "const Cart = require('./a')\nconst list = require('./list'), { load, save } = require('./each')\nconst anon = require('./anon')\nconst Shop = require('./named')\nconst second = require('./list').second\nfunction main() {\n  new Cart().add()\n  Cart.make()\n  list.one()\n  list.go()\n  load()\n  save()\n  anon()\n  new Shop().open()\n  second()\n}\n"),
        ("far.js", "const all = require('./index')\nconst { one } = require('./pass')\nfunction far() {\n  new all.Cart()\n  all.one()\n  one()\n  all.anon()\n  far(require('./each').LIMIT)\n}\n"),
        ("esm.mjs", "import Cart from './a.js'\nimport { load } from './each.js'\nexport function esm() {\n  new Cart()\n  load()\n}\n"),
        ("app.js", "var app = exports = module.exports = {}\napp.use = function use(f) { this.lazy() }\napp.lazy = () => 1\nfunction Old() {}\nOld.prototype.run = function () { return this.step() }\nOld.prototype.step = function () {}\nfunction later() { app.not = function () {} }\n"),
        ("uses.js", "const app = require('./app')\nfunction start() { app.use(1) }\n"),
        ("own.ts", "function shown() {}\nfunction kept() {}\nexport { shown }\n"),
    ]);
    let r = |s: &str| refs(&a, s);
    for (what, at) in [("a.js#Cart", &["main.js:7 CALLS", "far.js:4 CALLS", "esm.mjs:4 CALLS", "main.js:1 REFERENCES import"][..]), ("Cart.add", &["main.js:7 CALLS"]), ("Cart.make", &["main.js:8 CALLS"]), ("list.js#one", &["main.js:9 CALLS", "far.js:5 CALLS", "far.js:6 CALLS"]), ("list.js#go", &["main.js:10 CALLS"]), ("list.js#two", &["main.js:15 CALLS"]), ("list.js#inside", &["list.js:4 CALLS"]),
        ("each.js#load", &["main.js:11 CALLS", "esm.mjs:5 CALLS"]), ("each.js#save", &["main.js:12 CALLS"]), ("each.js#LIMIT", &["far.js:8 REFERENCES import"]), ("anon.js#exports", &["main.js:13 CALLS", "far.js:7 CALLS"]), ("named.js#Shop", &["main.js:14 CALLS"]), ("Shop.open", &["main.js:14 CALLS"]), ("app.js#use", &["uses.js:2 CALLS"]), ("app.js#lazy", &["app.js:2 CALLS"]), ("app.js#step", &["app.js:5 CALLS"])] {
        let found = r(what);
        for w in at { assert!(found.iter().any(|x| x == w), "{w} not in {found:?} of {what}"); }
    }
    for (what, exported) in [("a.js#Cart", true), ("a.js#inner", false), ("list.js#one", true), ("list.js#two", true), ("list.js#hidden", false), ("list.js#go", true), ("list.js#run", true), ("each.js#load", true), ("each.js#save", true), ("each.js#LIMIT", true), ("each.js#no", false), ("anon.js#exports", true), ("named.js#Shop", true), ("app.js#use", true), ("app.js#run", false), ("own.ts#shown", true), ("own.ts#kept", false)] {
        assert_eq!(a.select(what).unwrap().exported, exported, "{what}");
    }
}

#[test]
fn rust() {
    let (_d, a) = project(&[
        ("Cargo.toml", "[workspace]\nmembers=[\"a\",\"b\"]\n"),
        ("a/Cargo.toml", "[package]\nname=\"my-a\"\n[dependencies]\nserde=\"1\"\n"),
        ("a/src/lib.rs", "pub mod shapes;\nmod util { pub fn inner() {} }\npub use shapes::Square;\n/// Runs.\npub fn run() { util::inner(); shapes::area(&Square { side: 1 }); let s = Square::new(2); s.grow_by_two(); }\n"),
        ("a/src/shapes/mod.rs", "pub mod deep;\nuse serde::Serialize;\npub trait Shape { fn area(&self) -> u32; }\npub struct Square { pub side: u32 }\nimpl Square { pub fn new(side: u32) -> Self { Self::check(side); Square { side } }\n fn check(_: u32) {}\n pub fn grow_by_two(&self) {} }\nimpl Shape for Square { fn area(&self) -> u32 { self.side * deep::two() } }\npub fn area(s: &Square) -> u32 { s.area() }\n"),
        ("a/src/shapes/deep.rs", "use super::Square;\npub fn two() -> u32 { crate::run(); 2 }\npub fn mk() -> Square { Square::new(1) }\n"),
        ("b/Cargo.toml", "[package]\nname=\"b\"\n[dependencies]\nmy-a={path=\"../a\"}\n"),
        ("b/src/main.rs", "use my_a::{Square as Sq, shapes::{self, deep::two}};\nfn main() { my_a::run(); Sq::new(two()); shapes::area(&Sq::new(1)); }\n"),
    ]);
    let r = refs(&a, "run");
    assert_eq!(r, ["a/src/shapes/deep.rs:2 CALLS", "b/src/main.rs:2 CALLS"]);
    let n = refs(&a, "Square.new");
    for w in ["a/src/lib.rs:5 CALLS", "a/src/shapes/deep.rs:3 CALLS", "b/src/main.rs:2 CALLS"] { assert!(n.iter().any(|x| x == w), "{w} not in {n:?}"); }
    assert_eq!(refs(&a, "two").iter().filter(|r| r.ends_with("CALLS")).count(), 2, "{:?}", refs(&a, "two"));
    assert_eq!(refs(&a, "Square.check"), ["a/src/shapes/mod.rs:5 CALLS"]);
    assert_eq!(refs(&a, "inner"), ["a/src/lib.rs:5 CALLS"]);
    assert_eq!(refs(&a, "grow_by_two"), ["a/src/lib.rs:5 CALLS"]);
    let s = refs(&a, "Shape");
    assert!(s.iter().any(|r| r.contains("IMPLEMENTS")), "{s:?}");
    let g = a.code_graph().unwrap();
    let sq = a.select("Square").unwrap();
    assert!(g.out(g.idx(sq.id).unwrap()).any(|(e, j)| e.kind == EdgeKind::Implements && g.at(j).name() == "Shape"), "the type implements the trait, not the impl block");
    let d = deps(&a, "b/src/main.rs");
    assert!(d.iter().any(|x| x.starts_with("a/src/shapes/deep.rs use")) && d.contains(&"a/src/shapes/mod.rs use Square".to_string()) && !d.iter().any(|x| x.starts_with("a/src/lib.rs")), "a facade that passes a name on is not what is imported: {d:?}");
    assert!(deps(&a, "a/src/lib.rs").iter().any(|x| x.starts_with("a/src/shapes/mod.rs mod")));
    assert!(deps(&a, "a/src/shapes/mod.rs").iter().any(|x| x.starts_with("cargo:serde use")));
}

/// Paths that only name resolution can follow, found missing on real code.
#[test]
fn rust_indirection() {
    let (_d, a) = project(&[
        ("com/Cargo.toml", "[package]\nname=\"win-com\"\n"),
        ("com/src/lib.rs", "pub struct HResult;\npub enum Code { Fail, Fine }\nimpl HResult { pub fn ok() {} }\nimpl Clone for HResult { fn clone(&self) -> Self { HResult } }\n"),
        ("gpu/Cargo.toml", "[package]\nname=\"gpu\"\n"),
        ("gpu/src/lib.rs", "pub use win_com as com;\nmod dev;\nmod plain;\n"),
        ("gpu/src/dev.rs", "use crate::com::{\n    Code,\n    HResult,\n};\nuse crate::com::Code::*;\nfn f() { crate::com::HResult::ok(); Fail; }\n#[cfg(test)]\nmod tests {\n    use super::*;\n    #[test]\n    fn t() { HResult::ok(); super::f() }\n}\nmod sub;\n"),
        ("gpu/src/dev/sub.rs", "use super::*;\nfn g() { HResult::ok() }\n"),
        ("gpu/src/plain.rs", "mod tests { use super::*; }\n"),
    ]);
    let r = refs(&a, "HResult");
    for w in ["gpu/src/dev.rs:3 REFERENCES import", "com/src/lib.rs:3 HAS_TYPE", "com/src/lib.rs:4 HAS_TYPE"] { assert!(r.iter().any(|x| x == w), "{w} not in {r:?}"); }
    let r = refs(&a, "HResult.ok");
    for w in ["gpu/src/dev.rs:6 CALLS", "gpu/src/dev.rs:11 CALLS", "gpu/src/dev/sub.rs:2 CALLS"] { assert!(r.iter().any(|x| x == w), "{w} not in {r:?}"); }
    assert!(refs(&a, "Fail").iter().any(|x| x.starts_with("gpu/src/dev.rs:6")), "{:?}", refs(&a, "Fail"));
    assert!(refs(&a, "f").iter().any(|x| x == "gpu/src/dev.rs:11 CALLS"), "{:?}", refs(&a, "f"));
    let d = deps(&a, "gpu/src/dev.rs");
    assert!(d.iter().any(|x| x.starts_with("com/src/lib.rs use")), "the dependency is on the real crate: {d:?}");
    assert!(!deps(&a, "gpu/src/plain.rs").iter().any(|x| x.starts_with("gpu/src/lib.rs")), "`super` of an inline module is the file itself");
}

#[test]
fn go_standard_library_and_vendoring() {
    let (_d, a) = project(&[
        ("go/go.mod", "module std\n"), ("go/io/io.go", "package io\nfunc ReadAll() {}\n"), ("go/net/net.go", "package net\nimport \"io\"\nfunc F() { io.ReadAll() }\n"),
        ("app/go.mod", "module example.com/app\n"), ("app/vendor/example.com/x/x.go", "package x\nfunc X() {}\n"), ("app/main.go", "package main\nimport \"example.com/x\"\nfunc main() { x.X() }\n"),
    ]);
    assert_eq!(refs(&a, "ReadAll"), ["go/net/net.go:3 CALLS"]);
    assert_eq!(refs(&a, "X"), ["app/main.go:3 CALLS"]);
}

#[test]
fn python() {
    let (_d, a) = project(&[
        ("pkg/__init__.py", "from .shapes import Square\n"),
        ("pkg/shapes.py", "\"\"\"Shapes module.\"\"\"\nimport os\nfrom . import util\n\nclass Base:\n    \"\"\"Base doc.\"\"\"\n    def describe(self):\n        return self.area()\n    def area(self): return 0\n\nclass Square(Base):\n    def __init__(self, side):\n        self.side = side\n    def area(self):\n        return util.square(self.side)\n    def both(self):\n        return super().describe()\n"),
        ("pkg/util.py", "def square(x):\n    # why\n    return x * x\n"),
        ("main.py", "import pkg.util\nfrom pkg import Square as Sq, shapes\nfrom pkg.util import *\n\ndef run():\n    s = Sq(2)\n    pkg.util.square(3)\n    shapes.Base()\n    return square(s.both())\n"),
    ]);
    let r = refs(&a, "square");
    for w in ["pkg/shapes.py:15 CALLS", "main.py:7 CALLS", "main.py:9 CALLS"] { assert!(r.iter().any(|x| x == w), "{w} not in {r:?}"); }
    assert!(refs(&a, "Square").contains(&"main.py:6 CALLS".to_string()), "{:?}", refs(&a, "Square"));
    assert!(refs(&a, "Base").contains(&"main.py:8 CALLS".to_string()) && refs(&a, "Base").contains(&"pkg/shapes.py:11 EXTENDS".to_string()));
    assert_eq!(refs(&a, "Base.describe"), ["pkg/shapes.py:17 CALLS"]);
    assert_eq!(a.select("Base").unwrap().text, "Base doc.");
    assert!(deps(&a, "pkg/shapes.py").iter().any(|d| d.starts_with("pkg/util.py")));
    assert!(deps(&a, "main.py").iter().any(|d| d.starts_with("pkg/__init__.py")));
}

#[test]
fn go() {
    let (_d, a) = project(&[
        ("go.mod", "module example.com/app\n\ngo 1.22\n"),
        ("shapes/square.go", "package shapes\n\n// Square is square.\ntype Square struct{ Side int }\n\nfunc New(s int) *Square { return &Square{Side: double(s)} }\n"),
        ("shapes/area.go", "package shapes\n\nfunc (s *Square) Area() int { return s.Side * s.Side }\nfunc double(x int) int { return x * 2 }\n"),
        ("shapes/unused.go", "package shapes\n\nfunc Lonely() {}\n"),
        ("main.go", "package main\n\nimport (\n\t\"fmt\"\n\tsh \"example.com/app/shapes\"\n)\n\nfunc main() {\n\tvar s *sh.Square = sh.New(2)\n\tfmt.Println(s.Area())\n}\n"),
    ]);
    assert!(refs(&a, "New").contains(&"main.go:9 CALLS".to_string()), "{:?}", refs(&a, "New"));
    assert_eq!(refs(&a, "double"), ["shapes/square.go:6 CALLS"]);
    assert!(refs(&a, "Square").contains(&"main.go:9 HAS_TYPE".to_string()), "{:?}", refs(&a, "Square"));
    assert_eq!(refs(&a, "Square.Area"), ["main.go:10 CALLS"]);
    let d = deps(&a, "main.go");
    assert!(d.iter().any(|x| x.starts_with("shapes/square.go")) && !d.iter().any(|x| x.starts_with("shapes/unused.go")), "{d:?}");
    assert_eq!(a.select("Square").unwrap().text, "Square is square.");
}

#[test]
fn hostile_sources() {
    let deep = format!("const x = {}1{}", "(".repeat(20_000), ")".repeat(20_000));
    let (d, a) = project(&[("deep.ts", &deep), ("broken.rs", "fn ( { impl \u{0} pub struct"), ("empty.py", ""), ("bom.ts", "\u{feff}export const é = '😀'; export function ünïcode() { return é }\n"), ("crlf.go", "package a\r\n\r\nfunc F() {}\r\n"), ("sp ace/ü.ts", "export const q = 1\n"), ("x.d.ts", "declare module 'm' { export function f(): void }\n")]);
    std::fs::write(d.path().join("bin.ts"), [0xff, 0xfe, 0, 1, 2]).unwrap();
    std::fs::write(d.path().join("big.ts"), "x;".repeat(2_000_000)).unwrap();
    std::os::unix::fs::symlink("/etc/passwd", d.path().join("link.ts")).unwrap();
    std::os::unix::fs::symlink(d.path(), d.path().join("loop")).unwrap();
    a.refresh().unwrap();
    assert_eq!(a.select("F").unwrap().line, 3);
    assert_eq!(refs(&a, "é").len(), 1);
    assert_eq!(goto(&a, "bom.ts", 1, a.source("bom.ts").unwrap().trim_end().chars().count() as u32 - 2), ["bom.ts#é"]);
    assert!(a.read("link.ts", 10).is_err() && a.source("../../etc/passwd").is_err() && a.source("/etc/passwd").is_err());
    assert_eq!(a.read("sp ace/ü.ts:1-1", 10).unwrap().text, "export const q = 1");
}

/// `(language, pattern, code, lines that match)`
#[test]
fn patterns_find_code_by_example() {
    let run = |ext: &str, code: &str, p: &[(&str, &str)]| -> std::result::Result<Vec<(u64, serde_json::Value)>, String> {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), &[(&format!("f.{ext}"), code)]);
        let a = open(d.path());
        a.refresh().unwrap();
        let m: serde_json::Map<String, serde_json::Value> = p.iter().map(|(k, v)| (k.to_string(), (*v).into())).chain([("language".to_string(), ext.into())]).collect();
        let r = serde_json::to_value(a.analyze("pattern", &m).map_err(|e| e.to_string())?).unwrap();
        Ok(r["rows"].as_array().unwrap().iter().map(|r| (r[1].as_u64().unwrap(), r[4].clone())).collect())
    };
    let wrong = std::cell::RefCell::new(vec![]);
    let check = |ext: &str, code: &str, p: &str, want: &[u64]| { let got = run(ext, code, &[("pattern", p)]).map(|v| v.iter().map(|x| x.0).collect::<Vec<_>>()); if got.as_deref() != Ok(want) { wrong.borrow_mut().push(format!("{ext} {p}: {got:?}, not {want:?}")); } };
    let rs = "fn a() {\n  x.unwrap();\n  y.z().unwrap();\n  foo(1, bar(2), 3);\n  foo();\n  let v = foo(a, a);\n  if ok { return 1; }\n  // foo(9)\n  println!(\"{}\", q); w!{ let k = m![z.unwrap(), 2]; }\n}\npub async fn b(c: u8) -> u8 { c }\nimpl T { fn b(&self) {} }\nstruct S { a: u8 }\nfn g() { lock(); work(); unlock(); }\n";
    for (p, want) in [("$X.unwrap()", &[2, 3, 9][..]), ("foo($$$)", &[4, 5, 6]), ("foo($A)", &[]), ("foo($A, $A)", &[6]), ("foo($A, $B)", &[6]), ("foo($A, $$$, $B)", &[4, 6]), ("foo($$$, 3)", &[4]), ("bar($_)", &[4]), ("foo( 1,\n bar(2) , 3 )", &[4]), ("if $C { return $X; }", &[7]),
        ("let $V = $E;", &[6, 9]), ("fn $F($$$) -> $R { $$$ }", &[11]), ("pub async fn $F($$$) -> $R { $$$ }", &[11]), ("fn $F(&self) { $$$ }", &[12]), ("println!($$$)", &[9]), ("struct $N { a: $T }", &[13]), ("lock();\n$$$\nunlock();", &[14]), ("lock(); unlock();", &[]), ("work(); unlock();", &[14])] {
        check("rs", rs, p, want);
    }
    let ts = "import { a } from 'b'\nasync function f(x: number) { await g(x) }\nfunction h<T>(y: T): T { return y }\nclass K { m() { this.q = this.q } }\nconst z = a && a.b\nconst w = <any>z\nfor (const i of l) { await g(i) }\nl.forEach(async i => { await g(i) })\nconst s = `t${z}`, el$ = $el\ntry { g() } catch (e) {}\ng(...l)\n";
    for (p, want) in [("await $X", &[2, 7, 8][..]), ("function $F($$$) { $$$ }", &[2, 3]), ("$A && $A.$B", &[5]), ("$A.$B = $A.$B", &[4]), ("try { $$$ } catch ($E) {}", &[10]), ("import { $$$ } from 'b'", &[1]), ("$O.forEach(async $P => { $$$ })", &[8]), ("m() { $$$ }", &[4]), ("$el", &[9]), ("g(...$X)", &[11]), ("<any>$X", &[6])] {
        check("ts", ts, p, want);
    }
    assert!(wrong.borrow().is_empty(), "{:#?}", wrong.borrow());
    // Bodies, macros, and types that are left out.
    let rs2 = "impl<T> Wire for Disk {\n  fn go(&self) {} }\nfn a() {\n  matches!(x.kind(), A::B | C);\n  matches!(x, y,);\n  parse::<u8>(s);\n  match a {\n    1 => 2, _ => 3 }\n  vec![f(1); 3];\n  assert!(ok);\n  let v: Vec<u8> = g();\n}\n";
    for (p, want) in [("matches!($A, $B)", &[4, 5][..]), ("matches!($A)", &[]), ("impl Wire for $U { $$$ }", &[1]), ("impl $T for $U { $$$ }", &[1]), ("parse($$$)", &[6]), ("match $X { $$$ }", &[7]), ("vec![$X; 3]", &[9]), ("assert!($X, $$$)", &[10]), ("let $V = g();", &[11]), ("fn $F($$$) { $$$ }", &[2, 3])] { check("rs", rs2, p, want); }
    // How a text is quoted and whether a step is optional does not matter,
    // unless the pattern asks for it.
    let ts3 = "s.on('abort', f);\ns.on(\"abort\", f);\ns?.on('abort', f);\ns.on('about', f);\ncall?.(1);\ns!.off(s);\nt.off(s);\n";
    for (p, want) in [("$S.on(\"abort\", $F)", &[1, 2, 3][..]), ("$S.on('abort', $F)", &[1, 2, 3]), ("$S?.on($$$)", &[3]), ("call($$$)", &[5]), ("$S.off($S)", &[6])] { check("ts", ts3, p, want); }
    check("rs", "fn a() { f('a'); f(\"a\"); }\n", "f(\"a\")", &[1]);
    let ts2 = "switch (a) {\n case 1: f(); break\n default: g() }\nspeaking<string>('a')\nspeaking('b')\nconst x: number = h()\nclass K { switch(a) { return 1 } }\ninterface I { a: string; b(): void }\n";
    for (p, want) in [("switch ($A) { $$$ }", &[1][..]), ("speaking($$$)", &[4, 5]), ("speaking<$T>($$$)", &[4]), ("const $X = h()", &[6]), ("interface $I { $$$ }", &[8]), ("class $K { $$$ }", &[7])] { check("ts", ts2, p, want); }
    let go2 = "package p\ntype S struct {\n\ta int }\nfunc f() {\n\tswitch x {\n\tcase 1: g()\n\t}\n}\ntype I interface {\n\tM() }\n";
    for (p, want) in [("switch $X { $$$ }", &[5][..]), ("type $S struct { $$$ }", &[2]), ("type $I interface { $$$ }", &[9])] { check("go", go2, p, want); }
    assert!(wrong.borrow().is_empty(), "{:#?}", wrong.borrow());
    let one = |p: &[(&str, &str)]| run("ts", ts, p).unwrap().iter().map(|x| x.0).collect::<Vec<_>>();
    assert_eq!(one(&[("pattern", "await $X"), ("inside", "for (const $I of $L) { $$$ }")]), [7]);
    assert_eq!(one(&[("pattern", "await $X"), ("not_inside", "for (const $I of $L) { $$$ }")]), [2, 8]);
    assert_eq!(one(&[("pattern", "await g($I)"), ("inside", "for (const $I of $L) { $$$ }")]), [7], "a hole keeps its meaning");
    assert_eq!(one(&[("pattern", "await g($L)"), ("inside", "for (const $I of $L) { $$$ }")]), [0u64; 0]);
    assert_eq!(one(&[("pattern", "$F($$$)"), ("has", "await $X")]), [8]);
    assert_eq!(one(&[("pattern", "try { $$$ } catch ($E) { $$$ }"), ("not_has", "await $X")]), [10]);
    let go = "package p\nfunc f() error {\n\tx, err := g(1)\n\tif err != nil {\n\t\treturn err\n\t}\n\tdefer mu.Unlock()\n\tgo func() { x() }()\n\t_ = T{A: 1, B: 2}\n\treturn nil\n}\n";
    for (p, want) in [("if err != nil { return err }", &[4][..]), ("$A, err := $F($$$)", &[3]), ("defer $M.Unlock()", &[7]), ("go func() { $$$ }()", &[8]), ("T{$$$}", &[9]), ("func $F($$$) error { $$$ }", &[2]), ("$X, $E := $C\nif $E != nil { $$$ }", &[3])] {
        check("go", go, p, want);
    }
    let py = "def f(a, b=[]):\n    # c\n    try:\n        x(a)\n    except:\n        pass\n    if a == None: return 1\n    print(a, b, sep='')\nclass C(D):\n    def m(self): pass\nwith open(p) as h:\n    h.read()\n";
    for (p, want) in [("def $F($A, $B=[]):\n    $$$", &[1][..]), ("try:\n    $$$\nexcept:\n    pass", &[3]), ("$X == None", &[7]), ("print($$$, sep=$S)", &[8]), ("class $C(D):\n    $$$", &[9]), ("with open($P) as $H:\n    $$$", &[11])] {
        check("py", py, p, want);
    }
    assert!(wrong.borrow().is_empty(), "{:#?}", wrong.borrow());
    let parts = run("rs", rs, &[("pattern", "foo($FIRST, $$$REST)")]).unwrap();
    assert_eq!(parts[0].1, serde_json::json!({ "FIRST": "1", "REST": "bar(2), 3" }));
    for bad in ["", "$X", "$$$", "foo(", "if {"] { assert!(run("rs", rs, &[("pattern", bad)]).is_err(), "{bad}"); }
}

/// A call goes to the method of the type that its object has, not to every
/// method of that name.
#[test]
fn types_tell_methods_apart() {
    let calls = |a: &aperture_lib::Aperture, t: &str| refs(a, t).into_iter().filter(|r| r.ends_with("CALLS")).collect::<Vec<_>>();
    let ts = "import { Disk, make } from './s'\nclass Page { constructor(private d: Disk) {}\n run() { this.d.save() }\n}\nfunction a() { const m = make()\n m.save()\n}\nfunction b(d: Disk) {\n d.save()\n}\nfunction c(m: Map<string, string>) {\n m.save()\n}\nfunction e(x) {\n x.save()\n}\n";
    let (_d, a) = project(&[("s.ts", "export class Base { flush() {} }\nexport class Disk extends Base { save() {} }\nexport class Memory { save() {}\n flush() {} }\nexport function make(): Memory { return new Memory() }\n"), ("m.ts", ts)]);
    // `x` has no type, so it may be either; a `Map` is neither.
    assert_eq!(calls(&a, "Disk.save"), ["m.ts:3 CALLS", "m.ts:9 CALLS", "m.ts:15 CALLS"]);
    assert_eq!(calls(&a, "Memory.save"), ["m.ts:6 CALLS", "m.ts:15 CALLS"]);
    let (_d, a) = project(&[("s.py", "class Disk:\n    def save(self): pass\nclass Memory:\n    def save(self): pass\n"), ("m.py", "from s import Disk, Memory\nclass Page:\n    def __init__(self):\n        self.d = Disk()\n    def run(self):\n        self.d.save()\ndef a(m: Memory):\n    m.save()\n")]);
    assert_eq!(calls(&a, "Disk.save"), ["m.py:6 CALLS"]);
    assert_eq!(calls(&a, "Memory.save"), ["m.py:8 CALLS"]);
    let (_d, a) = project(&[("go.mod", "module x.y/z\n"), ("s.go", "package p\ntype Disk struct{}\nfunc (d *Disk) Save() {}\ntype Memory struct{}\nfunc (m *Memory) Save() {}\nfunc NewMemory() *Memory { return &Memory{} }\ntype Page struct { d *Disk }\n"), ("m.go", "package p\nfunc (p *Page) Run() {\n p.d.Save()\n}\nfunc a() {\n m := NewMemory()\n m.Save()\n}\n")]);
    assert_eq!(calls(&a, "Disk.Save"), ["m.go:3 CALLS"]);
    assert_eq!(calls(&a, "Memory.Save"), ["m.go:7 CALLS"]);
    let (_d, a) = project(&[("Cargo.toml", "[package]\nname = \"p\"\n"), ("src/lib.rs", "struct Disk;\nimpl Disk { fn save(&self) {} }\nstruct Memory;\nimpl Memory { fn new() -> Self { Memory }\n fn save(&self) {} }\nstruct Page { d: Disk }\nimpl Page { fn run(&self) {\n self.d.save();\n } }\nfn a() {\n let m = Memory::new();\n m.save();\n}\n")]);
    assert_eq!(calls(&a, "Disk.save"), ["src/lib.rs:8 CALLS"]);
    assert_eq!(calls(&a, "Memory.save"), ["src/lib.rs:12 CALLS"]);
}

/// A module is named only in front of what is in it, so a name that stands
/// alone in a macro is a variable, whatever modules there are.
#[test]
fn a_variable_in_a_macro_is_no_module() {
    let (_d, a) = project(&[("Cargo.toml", "[package]\nname = \"m\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"), ("src/lib.rs", "pub mod id;\npub mod b;\npub use id::*;\n"), ("src/id.rs", "pub fn make() -> u32 { 1 }\n"),
        ("src/b.rs", "use crate::*;\npub fn two(v: Vec<(u32, u32)>) { json!({ \"a\": v.iter().map(|(id, t)| json!({ \"id\": id })) }); }\npub fn three() -> u32 { id::make() }\n")]);
    let r = a.analyze("connection", &serde_json::from_value(serde_json::json!({ "path": "src/b.rs", "on": "src/id.rs" })).unwrap()).unwrap();
    assert_eq!(r.title, "src/b.rs uses 1 file of src/id.rs through 1 name, 1 time");
    let g = a.code_graph().unwrap();
    let id = g.files().find(|(_, n)| n.path() == "src/id.rs").unwrap().0;
    assert!(g.inc(id).filter(|(e, _)| e.kind.is_use() && *e.path() == *"src/b.rs").all(|(e, _)| e.line == 3));
}
/// One module reads several languages, and its rules are those of all of them.
#[test]
fn rules_are_found_by_every_name_of_a_language() {
    let m = aperture_lib::modules();
    for (a, b) in [("typescript", "javascript"), ("typescript", "tsx"), ("rust", "rs"), ("python", "py")] { assert!(std::ptr::eq(m.semantics(a), m.semantics(b)), "{a} and {b}"); }
    assert_eq!((m.semantics("cobol").separator, m.semantics("cobol").subtyping), (".", Subtyping::Nominal));
}
/// What `super` and `Self` are is up to the language.
#[test]
fn words_of_one_language_are_names_in_another() {
    let (_d, a) = project(&[("go.mod", "module x\n"), ("a.go", "package x\n\ntype Door struct{}\n\nfunc (self Door) Open() {}\n\ntype Gate struct{ super Door }\n\nfunc (this Gate) Open() { this.super.Open() }\n\nfunc (self Gate) Shut() { self.Open() }\n")]);
    assert_eq!(refs(&a, "Door.Open"), ["a.go:9 CALLS"]);
    assert_eq!(refs(&a, "Gate.Open"), ["a.go:11 CALLS"]);
}

/// From Flask, where `src/flask/sansio` stands in `src/flask`.
#[test]
fn a_directory_and_one_inside_it_are_tied() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), &[("p/__init__.py", ""), ("p/a.py", "from p.sans.b import b\ndef a(): b()\n"), ("p/c.py", "def c(): pass\n"), ("p/sans/__init__.py", ""), ("p/sans/b.py", "from p.c import c\ndef b(): c()\n")]);
    let a = open(d.path());
    let of = |x: &str, y: &str| {
        let r = a.analyze("connection", &serde_json::from_value(serde_json::json!({ "path": x, "on": y })).unwrap()).unwrap();
        let rule = r.notes.iter().find_map(|n| n.split("query = '").nth(1)?.split('\'').next().map(String::from)).unwrap();
        let Shape::Table { rows, .. } = a.analyze("ask", &serde_json::from_value(serde_json::json!({ "query": rule })).unwrap()).unwrap().shape else { panic!() };
        (r.title, rows.len())
    };
    assert_eq!(of("p/sans", "p"), ("p/sans uses 1 file of p through 1 name, 1 time".to_string(), 1));
    assert_eq!(of("p", "p/sans"), ("p uses 1 file of p/sans through 1 name, 1 time".to_string(), 1));
}

#[test]
fn a_move_is_seen_before_it_is_made() {
    // Files of one Go package see each other without an import, until one leaves.
    let (_d, a) = project(&[("go.mod", "module m\n\ngo 1.22\n"), ("a/one.go", "package a\n\nfunc One() int { return Two() }\n"), ("a/two.go", "package a\n\nfunc Two() int { return 2 }\n\nfunc Back() int { return One() }\n"), ("b/b.go", "package b\n")]);
    let circles = |a: &aperture_lib::Aperture, params: serde_json::Value| format!("{:?}", a.analyze("cycles", &serde_json::from_value(params).unwrap()).unwrap().shape).matches("depend on each other").count();
    assert_eq!((circles(&a, serde_json::json!({"depth": 1})), circles(&a, serde_json::json!({"depth": 1, "move": "a/two.go -> b"}))), (0, 1));
    // Two directories that do not exist yet; one deeper than the depth.
    let (_d, a) = project(&[("p/x.py", "from p import y\n\ndef x():\n    return y.y()\n"), ("p/y.py", "from p import x\n\ndef y():\n    return x.x()\n"), ("p/__init__.py", "")]);
    assert_eq!((circles(&a, serde_json::json!({"depth": 1})), circles(&a, serde_json::json!({"depth": 1, "move": "p/x.py -> new, p/y.py -> other"})), circles(&a, serde_json::json!({"depth": 1, "move": "p/x.py -> p/deep/er"}))), (0, 1, 0));
}

/// From CPython's `turtle.py`: what an attribute is stays open once something
/// unknown was assigned to it, which must not hide its calls.
#[test]
fn calls_on_an_unknown_receiver_are_possible() {
    let (_d, a) = project(&[("a.py", "class Stack:\n    def push(self, item): pass\nclass Raw:\n    def __init__(self, n):\n        self.buf = Stack()\n    def other(self):\n        self.buf = make(n)\n    def run(self):\n        self.buf.push(1)\n        Stack().push(2)\n")]);
    let Shape::Table { rows, columns } = a.analyze("ask", serde_json::json!({ "query": "find calls c where c calls \"a.py#Stack.push\" show c.line" }).as_object().unwrap()).unwrap().shape else { panic!() };
    assert_eq!(rows.len(), 2, "{columns:?} {rows:?}");
}

/// From `compare.Eq` and `compare.Eqer` of hugo.
#[test]
fn a_function_is_not_the_method_of_its_name() {
    let (_d, a) = project(&[("go.mod", "module m\n"), ("b/two.go", "package b\n\nfunc One() {}\n\ntype Eqer struct{}\n\nfunc (Eqer) Eq() { One() }\n\nfunc Eq() {}\n\nfunc (Eqer) Less() { One() }\n")]);
    let ask = |q: &str| { let Shape::Table { rows, .. } = a.analyze("ask", serde_json::json!({ "query": q }).as_object().unwrap()).unwrap().shape else { return 0 }; rows.len() };
    assert_eq!(ask("find functions f where \"b/two.go#Eq\" calls f"), 0);
    assert_eq!(ask("find functions f where \"b/two.go#Eqer.Eq\" calls f"), 1);
    assert_eq!(ask("find functions f where \"b/two.go#Less\" calls f"), 1);
}
/// Go imports a package, not the files of it whose names are used.
#[test]
fn a_package_is_imported_whole() {
    let (_d, a) = project(&[("go.mod", "module m\n"), ("a/a.go", "package a\n\nimport \"m/b\"\n\nfunc A() { b.One() }\n"), ("b/one.go", "package b\n\nfunc One() {}\n"), ("b/two.go", "package b\n\nimport \"m/c\"\n\nfunc Two() { c.C() }\n"), ("b/two_test.go", "package b\n\nimport \"m/d\"\n\nfunc TestTwo() { d.D() }\n"), ("c/c.go", "package c\n\nfunc C() {}\n"), ("d/d.go", "package d\n\nfunc D() {}\n")]);
    let ask = |d: &str| { let Shape::Table { rows, .. } = a.analyze("ask", serde_json::json!({ "query": format!("find files f where f.directory = \"a\" and f imports+ (files g where g.directory = \"{d}\")") }).as_object().unwrap()).unwrap().shape else { return 0 }; rows.len() };
    assert_eq!((ask("c"), ask("d")), (1, 0));
}
/// `crate::high::f()` needs no import, and is one all the same.
#[test]
fn a_layer_is_used_by_its_full_path_too() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), &[("aperture.toml", "[[layer]]\nname = \"high\"\npaths = [\"src/high.rs\"]\nmay_use = [\"low\"]\n[[layer]]\nname = \"low\"\npaths = [\"src/low.rs\"]\n"), ("Cargo.toml", "[package]\nname = \"r\"\nversion = \"0.1.0\"\n"), ("src/lib.rs", "pub mod low;\npub mod high;\n"), ("src/high.rs", "pub fn f() -> u8 { crate::low::a() }\n"), ("src/low.rs", "pub fn a() -> u8 { 1 }\n\npub fn b() -> u8 { crate::high::f() }\n")]);
    let a = open(d.path());
    let Shape::Findings { items } = a.analyze("layering", &Default::default()).unwrap().shape else { panic!() };
    assert_eq!(items.iter().map(|i| format!("{}:{}", i.at.path, i.at.line)).collect::<Vec<_>>(), ["src/low.rs:3"], "{items:?}");
}

/// Pytest passes fixtures by the names of parameters. From flask's `client`.
#[test]
fn a_fixture_is_used_by_the_tests_that_ask_for_it() {
    let (_d, a) = project(&[
        ("app.py", "def make():\n    return 1\n"),
        ("tests/conftest.py", "import pytest\nfrom app import make\nfrom kit import far\n\n@pytest.fixture\ndef client():\n    return make()\n\n@pytest.fixture(name=\"db\")\ndef db_fixture(client):\n    return client\n"),
        ("tests/kit.py", "import pytest\n\n@pytest.fixture\ndef far():\n    return 1\n"),
        ("tests/test_a.py", "import pytest\n\ndef test_a(client):\n    assert client\n\ndef test_b(db, tmp_path):\n    assert db\n\n@pytest.mark.usefixtures(\"client\")\ndef test_c():\n    pass\n\ndef test_d(far):\n    pass\n\ndef helper(client):\n    return client\n"),
        ("tests/own/test_e.py", "import pytest\n\n@pytest.fixture\ndef client(client):\n    return client\n\ndef test_e(client):\n    assert client\n"),
        ("other/test_f.py", "def test_f(client):\n    assert client\n"),
    ]);
    let users = |of: &str| -> Vec<String> { let mut v: Vec<String> = a.refs(of, Policy::Best, &[], 50).unwrap().references.iter().map(|r| format!("{}:{}", r.path, r.line)).collect(); v.sort(); v };
    assert_eq!(users("tests/conftest.py#client"), ["tests/conftest.py:10", "tests/own/test_e.py:4", "tests/test_a.py:3", "tests/test_a.py:9"]);
    assert_eq!(users("tests/conftest.py#db_fixture"), ["tests/test_a.py:6"]);
    assert_eq!(users("tests/kit.py#far"), ["tests/conftest.py:3", "tests/test_a.py:13"]);
    assert_eq!(users("tests/own/test_e.py#client"), ["tests/own/test_e.py:7"]);
}

/// From opencode's `provider.ts`: its most complex function is an argument.
#[test]
fn a_function_given_to_a_call_has_a_complexity() {
    let (_d, a) = project(&[("a.ts", "import { make } from './i'\nexport const state = make(async () => {\n  let n = 0\n  for (const a of [1, 2]) { if (a > 1) { n++ } }\n  return n\n})\nexport const plain = async () => { if (1 > 2) { return 1 } return 2 }\nexport const size = 1 > 2 ? 3 : 4\n"), ("i.ts", "export const make = (f: () => unknown) => f\n")]);
    let Shape::Ranking { items, .. } = a.analyze("complexity", &Default::default()).unwrap().shape else { panic!() };
    let of = |n: &str| items.iter().find(|i| i.label == n).map(|i| i.value);
    assert_eq!((of("state"), of("plain"), of("size")), (Some(3.0), Some(2.0), None));
}

#[test]
fn what_the_go_tools_call_or_never_build_is_not_unused() {
    let (_d, a) = project(&[
        ("go.mod", "module x\n"),
        ("a.go", "package main\n\nimport _ \"unsafe\"\n\n//go:linkname entry other.entry\nfunc entry()\n\nfunc inAssembly(n int) int\n\n//export fromC\nfunc fromC() {}\n\nfunc forgotten() {}\n\nfunc main() {}\n"),
        ("testdata/b.go", "package b\n\nfunc example() {}\n"),
    ]);
    let Shape::Findings { items } = a.analyze("unused", &Default::default()).unwrap().shape else { panic!() };
    let said: Vec<&str> = items.iter().map(|i| i.message.as_str()).collect();
    assert_eq!(said, ["function forgotten has no known uses"]);
}

#[test]
fn uses_through_an_interface_are_told() {
    let (_d, a) = project(&[
        ("go.mod", "module x\n"),
        ("a.go", "package x\n\ntype Rule interface {\n\tEqual() bool\n}\n\ntype A struct{}\n\nfunc (a A) Equal() bool { return true }\n\nfunc all(v []Rule) {\n\tfor _, r := range v {\n\t\tr.Equal()\n\t}\n}\n"),
    ]);
    let r = a.refs("a.go#A.Equal", Policy::Best, &[], 100).unwrap();
    assert_eq!(r.total, 0);
    assert_eq!(r.through.iter().map(|t| (t.symbol.qualified_name.as_str(), t.uses)).collect::<Vec<_>>(), [("Rule.Equal", 1)]);
    assert!(r.caution.unwrap().starts_with("Calls through a supertype may reach it as well: 1 of Rule.Equal."));
    assert!(a.refs("a.go#Rule.Equal", Policy::Best, &[], 100).unwrap().through.is_empty());
}

/// A style is used by the component that asks for it, and a rule keeps one
/// that has a home from being written again.
#[test]
fn style_sheets() {
    let files = [
        ("aperture.toml", "[[rule]]\nid = \"one-fade\"\nlanguage = \"css\"\npattern = \"mask-image: $X\"\nmessage = \"compose fade.module.css\"\nseverity = \"error\"\nexcept = [\"fade.module.css\"]\n"),
        ("tokens.css", ":root { --ramp: transparent, black; --old: 1px; }\n.page { margin: 0; }\n"),
        ("fade.module.css", ".fade { mask-image: linear-gradient(to top, var(--ramp)); }\n"),
        ("box.module.css", ".box { composes: fade from \"./fade.module.css\"; }\n.box:hover { color: red; }\n.is-open { top: 0; }\n.dead { top: 0; }\n"),
        ("box.tsx", "import styles from './box.module.css'\nexport function Box(p: { open: boolean }) { return <div className={p.open ? styles['is-open'] : styles.box} /> }\nexport const all = (kind: string) => 'npm i --old ' + kind\n"),
    ];
    let (d, a) = project(&files);
    assert_eq!(names(&a.outline("box.module.css").unwrap()), ["selector box", "selector box", "selector is-open", "selector dead"]);
    // The two rules are one class.
    assert_eq!(refs(&a, "box.module.css#box"), ["box.tsx:2 REFERENCES"]);
    assert_eq!(refs(&a, "box.module.css#is-open"), ["box.tsx:2 REFERENCES"]);
    assert_eq!(refs(&a, "--ramp"), ["fade.module.css:1 REFERENCES"]);
    assert_eq!(refs(&a, "fade.module.css#fade"), ["box.module.css:1 REFERENCES import"]);
    let said = |id: &str| -> Vec<String> { let Shape::Findings { items } = a.analyze(id, &Default::default()).unwrap().shape else { panic!() }; items.iter().map(|i| format!("{}: {}", i.at.path, i.message)).collect() };
    assert_eq!(said("unused"), ["box.module.css: selector dead has no known uses", "tokens.css: custom_property --old has no known uses"]);
    assert_eq!(said("rules"), Vec::<String>::new());
    // Written again beside the first one.
    std::fs::write(d.path().join("box.module.css"), ".box { mask-image: linear-gradient(to left, var(--ramp)); }\n.is-open { top: 0; }\n").unwrap();
    a.refresh().unwrap();
    assert_eq!(said("rules"), ["box.module.css: compose fade.module.css"]);
}

#[test]
fn implementation_dependency_belongs_to_the_file_that_writes_it() {
    let (_d,a)=project(&[
        ("aperture.toml",r#"
[[layer]]
name="types"
paths=["src/types.rs"]
[[layer]]
name="traits"
paths=["src/traits.rs"]
[[layer]]
name="adapter"
paths=["src/adapter.rs"]
may_use=["types"]
"#),
        ("Cargo.toml","[package]\nname='sample'\nversion='0.1.0'\n"),
        ("src/lib.rs","pub mod types;\npub mod traits;\npub mod adapter;\n"),
        ("src/types.rs","pub struct Resource;\n"),
        ("src/traits.rs","pub trait Access {}\n"),
        ("src/adapter.rs","use crate::types::Resource;\nimpl crate::traits::Access for Resource {}\n"),
    ]);
    let Shape::Findings{items}=a.analyze("layering",&Default::default()).unwrap().shape else{panic!()};
    assert_eq!(items.iter().map(|i|(i.at.path.as_str(),i.at.line)).collect::<Vec<_>>(),[("src/adapter.rs",2)],"{items:?}");
}
