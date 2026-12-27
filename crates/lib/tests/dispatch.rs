//! Calls that reach what they run by way of a supertype, a table or a value.
mod common;
use common::*;

/// Rows of `caller > callee`, with `?` before those that are only possible.
fn calls(files: &[(&str, &str)]) -> Vec<String> {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), files);
    let a = open(d.path());
    a.refresh().unwrap();
    let q = serde_json::json!({ "query": "find functions a, functions f where a calls f show a.qname, f.qname", "limit": 1000 });
    let r = serde_json::to_value(a.analyze("ask", q.as_object().unwrap()).unwrap()).unwrap();
    let mut v: Vec<String> = r["rows"].as_array().unwrap().iter().map(|r| { let r = r.as_array().unwrap(); format!("{}{} > {}", if r.get(2).is_some_and(|s| s != "yes") { "?" } else { "" }, r[0].as_str().unwrap(), r[1].as_str().unwrap()) }).collect();
    v.sort();
    v
}
#[track_caller]
fn has(got: &[String], want: &[&str], not: &[&str]) {
    for w in want { assert!(got.iter().any(|g| g == w), "no `{w}` in {got:#?}"); }
    for w in not { assert!(!got.iter().any(|g| g.trim_start_matches('?') == *w), "`{w}` in {got:#?}"); }
}
#[test]
fn typescript() {
    let got = calls(&[("a.ts", "export interface Wire { send(x: number): void; run: (n: number) => void }
export abstract class Base { abstract open(): void; start() { this.open() } }
export class Sub extends Base { open() {} }
export class Net implements Wire { send(x: number) {} run(n: number) {} }
export const typed: Wire = { send(x) {}, run(n) {} }
export function make(): Wire { return { send(x) {}, run: (n) => {} } }
export function drive(w: Wire) { w.send(1); w.run(2) }
export class Other { send(a: number, b: number) {} }
export function hand() { listen({ onData() {} }) }
declare function listen(x: any): void
")]);
    has(&got, &["drive > Wire.send", "?drive > Net.send", "?drive > Net.run", "?drive > typed.send", "?drive > make.send", "?drive > make.run", "?Base.start > Sub.open", "?hand > hand.onData"], &["drive > Other.send"]);
}
#[test]
fn rust() {
    let got = calls(&[("Cargo.toml", "[package]\nname = \"p\"\n"), ("src/lib.rs", "pub trait Wire { fn send(&self); fn twice(&self) { self.send(); } }
pub struct Net; pub struct Disk;
impl Wire for Net { fn send(&self) {} }
impl Wire for Disk { fn send(&self) {} fn twice(&self) {} }
impl Disk { pub fn other(&self) {} }
pub fn dynamic(w: &dyn Wire) { w.send(); w.twice(); }
pub fn generic<T: Wire>(w: T) { w.send(); }
")]);
    has(&got, &["?dynamic > Net.send", "?dynamic > Disk.send", "?dynamic > Disk.twice", "?generic > Net.send", "?Wire.twice > Net.send"], &["dynamic > Disk.other"]);
}
#[test]
fn go() {
    let got = calls(&[("go.mod", "module m\n"), ("a.go", "package m
type Reader interface { Read(n int) int }
type Closer interface { Close() }
type Both interface { Reader; Closer }
type Base struct{}
func (b *Base) Close() {}
type File struct{ Base }
func (f *File) Read(n int) int { return n }
type Odd struct{}
func (o Odd) Read() {}
func use(r Reader) { r.Read(1) }
func all(b Both) { b.Close() }
func plain(b *Base) { b.Close() }
")]);
    has(&got, &["?use > File.Read", "?all > Base.Close", "plain > Base.Close"], &["use > Odd.Read"]);
}
#[test]
fn python() {
    let got = calls(&[("a.py", "from abc import ABC, abstractmethod
class Port(ABC):
    @abstractmethod
    def send(self): ...
class Impl(Port):
    def send(self): pass
class Deep(Impl):
    def send(self): pass
def use(p: Port): p.send()
")]);
    has(&got, &["?use > Impl.send", "?use > Deep.send"], &["Port.send > Port.send"]);
}
/// Code that only the outside can run is never said to be certainly unused.
#[test]
fn from_outside() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), &[("Cargo.toml", "[package]\nname = \"p\"\n"), ("src/lib.rs", "pub struct A;\nimpl std::fmt::Display for A { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { Ok(()) } }\nfn lost() {}\n"), ("b.py", "class E(Exception):\n    def __str__(self): return ''\n    def gone(self): pass\nclass F:\n    def gone2(self): pass\n")]);
    let a = open(d.path());
    a.refresh().unwrap();
    let r = serde_json::to_value(a.analyze("ask", serde_json::json!({ "query": "find functions f where nothing calls f show f.name" }).as_object().unwrap()).unwrap()).unwrap();
    let mut got: Vec<String> = r["rows"].as_array().unwrap().iter().map(|r| format!("{} {}", r[0].as_str().unwrap(), r[1].as_str().unwrap())).collect();
    got.sort();
    assert_eq!(got, ["__str__ possibly", "fmt possibly", "gone possibly", "gone2 yes", "lost yes"]);
}
/// What a package of others offers is none of ours, whatever its name; what
/// comes from nowhere may be.
#[test]
fn outside() {
    let got = calls(&[("go.mod", "module x.y/z\n\ngo 1.22\n"), ("a.go", r#"package z
import (
	"errors"
	"x.y/z/gen"
)
type List struct{}
func New() *List { return nil }
func Make() {}
func fails() error { return errors.New("no") }
func builds() { gen.Make() }
"#)]);
    has(&got, &["?builds > Make"], &["fails > New"]);
    let got = calls(&[("a.ts", "import { render } from 'react-dom'
import { draw } from './generated'
import * as fs from 'fs'
render(); draw(); fs.open('x')
export function go() { render(); draw(); fs.open('x') }
"), ("b.ts", "export function render() {}\nexport function draw() {}\nexport class Door { open(x: string) {} }\n")]);
    has(&got, &["?go > draw"], &["go > render", "go > Door.open"]);
    let got = calls(&[("a.py", "import json\nfrom .gone import load\ndef go():\n    json.dump(1)\n    load()\n"), ("b.py", "def dump(x): pass\ndef load(): pass\n")]);
    has(&got, &["?go > load"], &["go > dump"]);
    let got = calls(&[("Cargo.toml", "[package]\nname = \"p\"\n[dependencies]\nserde_json = \"1\"\n"), ("src/lib.rs", "pub struct Door;\nimpl Door { pub fn from_str(_: &str) {} }\nfn go() { let _ = serde_json::from_str(\"1\"); }\n")]);
    has(&got, &[], &["go > Door.from_str"]);
}
/// An answer about several definitions of one name says so.
#[test]
fn one_name_of_several() {
    let (_d, a) = project(&[("a.ts", "export function load() {}\nexport function one() { load() }\n"), ("b.ts", "export function load() {}\nexport function two() { load() }\nexport class Box { one = 1 }\n")]);
    let notes = |q: &str| serde_json::to_value(a.analyze("ask", serde_json::json!({ "query": q }).as_object().unwrap()).unwrap()).unwrap()["notes"].to_string();
    let n = notes("find functions f where f calls \"load\"");
    assert!(n.contains("2 definitions") && n.contains("a.ts#load") && n.contains("b.ts#load"), "{n}");
    assert!(!notes("find functions f where f calls \"a.ts#load\"").contains("definitions"));
    // A field has the name too, but nobody asks for the callers of one.
    assert!(!notes("find functions f where \"one\" calls f").contains("definitions"));
}
/// Certain rows are not hidden behind those that only have a name in common.
#[test]
fn few_guesses() {
    let mut many = String::from("export function low() {}\nexport class Real { step() { low() } }\nexport function sure() { new Real().step() }\n");
    // Too many have the name for any of them to be a good guess.
    for i in 0..5 { many.push_str(&format!("export class Other{i} {{ step() {{}} }}\n")); }
    for i in 0..60 { many.push_str(&format!("export function g{i}(x: any) {{ x.step() }}\n")); }
    let (_d, a) = project(&[("a.ts", &many)]);
    let ask = |limit: u64, q: &str| serde_json::to_value(a.analyze("ask", serde_json::json!({ "query": q, "limit": limit }).as_object().unwrap()).unwrap()).unwrap();
    let q = "find functions f where f calls+ \"low\" show f.name";
    let r = ask(0, q);
    let rows = r["rows"].as_array().unwrap();
    // Over several steps one wrong guess would bring all that lies behind it.
    assert_eq!(rows.len(), 2, "{r:#}");
    assert!(r["notes"].to_string().contains("60 more would fit"), "{r:#}");
    assert_eq!((ask(0, &format!("{q} limit 1000"))["rows"].as_array().unwrap().len(), ask(500, q)["rows"].as_array().unwrap().len()), (2, 2));
    // Those that no name is needed for all stay.
    let mut many = String::from("export interface Wire { send(): void }\nexport class Net implements Wire { send() {} }\n");
    for i in 0..5 { many.push_str(&format!("export class Other{i} {{ send(a: number) {{}} }}\n")); }
    for i in 0..40 { many.push_str(&format!("export function t{i}(w: Wire) {{ w.send() }}\nexport function u{i}(x: any) {{ x.send() }}\n")); }
    let (_d, b) = project(&[("a.ts", &many)]);
    let r = serde_json::to_value(b.analyze("ask", serde_json::json!({ "query": "find functions f where f calls \"Net.send\" show f.name" }).as_object().unwrap()).unwrap()).unwrap();
    let names: Vec<&str> = r["rows"].as_array().unwrap().iter().map(|r| r[0].as_str().unwrap()).collect();
    assert!(names[..40].iter().all(|n| n.starts_with('t')) && names[40..].iter().all(|n| n.starts_with('u')) && names.len() == 60, "{names:?}");
}
/// Calls that only names hold together are no path, unless that is asked for.
#[test]
fn paths_of_known_calls() {
    let mut many = String::from("export function low() {}\nexport class Real { step() { low() } }\nexport function sure() { new Real().step() }\nexport function loose(x: any) { x.step() }\n");
    for i in 0..5 { many.push_str(&format!("export class Other{i} {{ step() {{}} }}\n")); }
    let (_d, a) = project(&[("a.ts", &many)]);
    let ask = |q: &str| serde_json::to_value(a.analyze("ask", serde_json::json!({ "query": q }).as_object().unwrap()).unwrap()).unwrap();
    assert_eq!(ask("find call path from \"sure\" to \"low\"")["rows"][0][1], "sure → Real.step → low");
    let r = ask("find call path from \"loose\" to \"low\"");
    assert!(r["rows"].as_array().unwrap().is_empty() && r["notes"].to_string().contains("No known calls lead there. 1 would"), "{r:#}");
    assert_eq!(ask("find call path from \"loose\" to \"low\" limit 1000")["rows"][0][2], "possibly");
}
/// Who sees no more must not take what is shown for all.
#[test]
fn callers_say_if_there_are_more() {
    let (_d, a) = project(&[("a.ts", "export function a() {}\nexport function b() { a() }\nexport function c() { b() }\nexport function d() { c() }\n")]);
    assert_eq!([1, 2, 3].map(|n| a.calls("a", aperture_lib::store_api::Direction::In, n, 100).unwrap().2), [1, 1, 0]);
    // Each at the line of its call, not that of the function around it.
    let (_d, a) = project(&[("a.ts", "export function a() {}\nexport function b() {\n  a()\n  a()\n}\n")]);
    let (t, ..) = a.calls("a", aperture_lib::store_api::Direction::In, 1, 100).unwrap();
    assert_eq!((t.children.len(), t.children[0].at.as_ref().unwrap().line, t.children[0].label.as_str()), (1, 3, "b (also in line 4)"));
}
/// What a limit leaves out is the furthest and the least certain.
#[test]
fn a_limit_keeps_the_nearest_callers() {
    use aperture_lib::store_api::Direction::In;
    let mut src = "export function a() {}\nexport function b() { a() }\n".to_string();
    for i in 0..5 { src.push_str(&format!("export function far{i}() {{ b() }}\n")); }
    src.push_str("export function z() { a() }\n");
    let (_d, p) = project(&[("a.ts", &src)]);
    let (t, cut, _) = p.calls("a", In, 9, 4).unwrap();
    assert_eq!((t.children.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), t.children[0].children.len(), cut), (vec!["b (3 more not shown)", "z"], 2, true));
    assert!(!p.calls("a", In, 9, 7).unwrap().1, "all of them fit");
    // Guesses come after what is known, also where they stand first.
    let (_d, p) = project(&[("a.ts", "export function guess(x: any) { x.step() }\nexport class C { step() {} }\nexport function sure() { new C().step() }\n")]);
    let (t, ..) = p.calls("C.step", In, 1, 1).unwrap();
    assert_eq!(t.children[0].label, "sure");
}
