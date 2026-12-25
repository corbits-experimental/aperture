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
