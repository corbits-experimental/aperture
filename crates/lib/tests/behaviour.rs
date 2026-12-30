//! What a rewritten function no longer does.
mod common;
use aperture_lib::model::*;
use common::*;
use serde_json::{Value, json};

fn run(a: &aperture_lib::Aperture, id: &str, p: Value) -> Report { a.analyze(id, p.as_object().unwrap()).unwrap() }

/// `rule file:line` of each finding between two versions of some files, and
/// what the last one says.
fn lost(old: &[(&str, &str)], new: &[(&str, &str)]) -> (Vec<String>, String) {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(root, old);
    git(root, &["init", "-q", "-b", "main"]);
    commit(root, "one");
    write(root, new);
    let r = run(&open(root), "lost-behaviour", json!({ "from": "HEAD" }));
    let Shape::Findings { items } = &r.shape else { panic!() };
    // Committed or not, it is the same change.
    commit(root, "two");
    let after = run(&open(root), "lost-behaviour", json!({ "from": "HEAD^", "to": "HEAD" }));
    let Shape::Findings { items: again } = &after.shape else { panic!() };
    assert_eq!(items, again);
    (items.iter().map(|f| format!("{} {}:{}", f.rule, f.at.path, f.at.line)).collect(), items.last().map(|f| f.message.clone()).unwrap_or_else(|| r.notes.join(" ")))
}
fn none(old: &str, new: &str) { let (v, _) = lost(&[("a.ts", old)], &[("a.ts", new)]); assert!(v.is_empty(), "{v:?}\n{new}"); }

const SAVE: &str = "export async function save(order: Order, store: Store, lease: Lease) {\n  if (lease.aborted) return;\n  await store.open(order.id);\n  try {\n    const row = parse(order.text);\n    await store.put(order.id, row);\n  } catch (e) {\n    report(e);\n  } finally {\n    lease.release();\n  }\n}\nfunction parse(t: string) { return JSON.parse(t) }\nfunction report(e: unknown) { console.error(e) }\n";

#[test]
fn each_kind_of_loss() {
    // Everything at once, under another name and in another file.
    let new = "export async function saveOrder(order: Order, store: Store, lease: Lease) {\n  await store.open(order.id);\n  if (lease.aborted) return;\n  const parsed = parse(order.text);\n  store.put(order.id, parsed);\n  lease.release();\n}\nfunction parse(t: string) { return JSON.parse(t) }\nfunction report(e: unknown) { console.error(e) }\n";
    let (v, _) = lost(&[("a.ts", SAVE)], &[("a.ts", &new.replace("saveOrder", "save"))]);
    assert_eq!(v, ["catch-dropped a.ts:4", "await-dropped a.ts:5", "check-reordered a.ts:2", "cleanup-dropped a.ts:6"]);
}
#[test]
fn a_rewrite_that_keeps_it() {
    // Variables renamed, the work moved into a new function, handlers written
    // another way.
    none(SAVE, &SAVE.replace("row", "parsed").replace("order", "o"));
    none(SAVE, "export async function save(order: Order, store: Store, lease: Lease) {\n  if (lease.aborted) return;\n  await store.open(order.id);\n  try {\n    await write(order, store);\n  } catch (e) {\n    report(e);\n  } finally {\n    done(lease);\n  }\n}\nasync function write(order: Order, store: Store) {\n  const row = parse(order.text);\n  await store.put(order.id, row);\n}\nfunction done(lease: Lease) { lease.release(); }\nfunction parse(t: string) { return JSON.parse(t) }\nfunction report(e: unknown) { console.error(e) }\n");
    none("export async function f(s: S) {\n  try { await s.load(1); } catch (e) { log(e); }\n}\n", "export function f(s: S) {\n  return s.load(1).catch(e => log(e));\n}\n");
    none("export async function f(s: S) {\n  await s.a(1);\n  await s.b(2);\n}\n", "export async function f(s: S) {\n  await Promise.all([s.a(1), s.b(2)]);\n}\n");
    // It has no promise to give any more.
    none("export async function f() {\n  await g(1);\n  h();\n}\nasync function g(n: number): Promise<void> { k(n) }\n", "export async function f() {\n  g(1);\n  h();\n}\nfunction g(n: number): void { k(n) }\n");
    // Who calls it catches now.
    none("export function f(s: string) {\n  try { return parse(s); } catch { return null; }\n}\nexport function main(s: string) { show(f(s)); }\n", "export function f(s: string) {\n  return parse(s);\n}\nexport function main(s: string) { try { show(f(s)); } catch { show(null); } }\n");
}
#[test]
fn into_a_helper_that_loses_it() {
    let (v, says) = lost(&[("a.ts", SAVE)], &[("a.ts", &SAVE.replace("    await store.put(order.id, row);", "    write(order, store, row);").replace("function report", "async function write(order: Order, store: Store, row: Row) { store.put(order.id, row); }\nfunction report"))]);
    assert_eq!(v, ["await-dropped a.ts:14"], "{says}");
    assert_eq!(says, "save no longer awaits store.put(…), and nothing takes its result");
}
#[test]
fn other_languages() {
    let py = "async def save(order, store, lease):\n    try:\n        row = parse(order)\n        await store.put(row)\n    except ValueError:\n        report(order)\n    finally:\n        lease.release()\n";
    let (v, _) = lost(&[("a.py", py)], &[("a.py", "async def save(order, store, lease):\n    row = parse(order)\n    store.put(row)\n    lease.release()\n")]);
    assert_eq!(v, ["catch-dropped a.py:2", "await-dropped a.py:3", "cleanup-dropped a.py:4"]);
    let rs = "pub async fn save(s: &Store, o: Order) { s.open(1).await; s.put(o).await; }\n";
    let (v, _) = lost(&[("src/lib.rs", rs)], &[("src/lib.rs", &rs.replace("s.put(o).await", "s.put(o)"))]);
    assert_eq!(v, ["await-dropped src/lib.rs:1"]);
    let go = "package p\nfunc save(m *Lock, n int) {\n\tm.Lock()\n\tdefer m.Unlock()\n\twork(n)\n}\n";
    let (v, _) = lost(&[("a.go", go)], &[("a.go", "package p\nfunc save(m *Lock, n int) {\n\tm.Lock()\n\twork(n)\n\tm.Unlock()\n}\n")]);
    assert_eq!(v, ["cleanup-dropped a.go:5"]);
}
#[test]
fn too_little_left() {
    let (v, says) = lost(&[("a.ts", SAVE)], &[("a.ts", "export async function save(order: Order) {\n  const x = one(order); two(x); three(x); four(x); store.put(x);\n}\nfunction parse(t: string) { return JSON.parse(t) }\nfunction report(e: unknown) { console.error(e) }\n")]);
    assert!(v.is_empty() && says.contains("1 changed function not judged"), "{v:?} {says}");
}
/// The line that lost its `try` is as it was: it is still told, alone and as
/// part of the bigger reports.
#[test]
fn on_a_line_that_did_not_change() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let old = "export function f(s: Store) {\n  const a = s.name;\n  try {\n    s.put(a);\n  } catch (e) {\n    s.log(e);\n  }\n}\n";
    write(root, &[("a.ts", old)]);
    git(root, &["init", "-q", "-b", "main"]);
    commit(root, "one");
    let a = open(root);
    let same = run(&a, "lost-behaviour", json!({ "from": "HEAD", "to": "HEAD" }));
    assert!(matches!(&same.shape, Shape::Findings { items } if items.is_empty()));
    write(root, &[("a.ts", "export function f(s: Store) {\n  const a = s.name;\n    s.put(a);\n}\n")]);
    commit(root, "two");
    let a = open(root);
    for id in ["lost-behaviour", "problems", "review"] {
        let r = serde_json::to_string(&run(&a, id, json!({ "from": "HEAD^", "to": "HEAD" }))).unwrap();
        assert!(r.contains("catch-dropped"), "{id}: {r}");
    }
}

#[test]
fn what_is_gone_altogether() {
    let go = "package a\n\nfunc f(p string) error {\n\th, err := os.Open(p)\n\tif err != nil {\n\t\treturn err\n\t}\n\tdefer h.Close()\n\treturn read(h)\n}\n";
    let (v, says) = lost(&[("a.go", go)], &[("a.go", &go.replace("\tdefer h.Close()\n", ""))]);
    assert_eq!(v, ["cleanup-dropped a.go:3"], "{says}");
    assert_eq!(says, "f ran h.Close() on every way out and no longer does at all");
    // Nothing is opened any more, or whoever calls has to close it now.
    for new in ["package a\n\nfunc f(p string) error {\n\th, err := os.ReadFile(p)\n\tif err != nil {\n\t\treturn err\n\t}\n\treturn read(h)\n}\n", "package a\n\nfunc f(p string) (*os.File, error) {\n\th, err := os.Open(p)\n\tif err != nil {\n\t\treturn nil, err\n\t}\n\tread(h)\n\treturn h, nil\n}\n"] {
        let (v, says) = lost(&[("a.go", go)], &[("a.go", new)]);
        assert!(v.is_empty(), "{v:?} {says}");
    }
    let ts = "export async function f(s: S, l: L) {\n  const x = await l.take(1);\n  try {\n    await s.put(x);\n  } finally {\n    x.release();\n  }\n}\n";
    assert_eq!(lost(&[("a.ts", ts)], &[("a.ts", "export async function f(s: S, l: L) {\n  const x = await l.take(1);\n  await s.put(x);\n}\n")]).0, ["cleanup-dropped a.ts:1"]);
}
#[test]
fn a_promise_is_no_answer() {
    let ts = "export async function f(s: S) {\n  if (!(await s.has(1))) return;\n  s.go();\n}\n";
    let (v, says) = lost(&[("a.ts", ts)], &[("a.ts", &ts.replace("(await s.has(1))", "s.has(1)"))]);
    assert_eq!(v, ["await-dropped a.ts:2"], "{says}");
    let ts = "export async function f(s: S) {\n  try {\n    return await s.get(1);\n  } catch (e) {\n    return null;\n  }\n}\n";
    assert_eq!(lost(&[("a.ts", ts)], &[("a.ts", &ts.replace("await ", ""))]).0, ["await-dropped a.ts:3"]);
    // Nobody catches here, so whoever calls gets the same promise.
    none("export async function f(s: S) {\n  s.log(1);\n  return await s.get(1);\n}\n", "export async function f(s: S) {\n  s.log(1);\n  return s.get(1);\n}\n");
    // It is given something else, and is still the only one.
    assert_eq!(lost(&[("a.ts", "export async function f(s: S) {\n  s.log(1);\n  await s.boot({ a: 1 }).catch(e => s.log(e));\n}\n")], &[("a.ts", "export async function f(s: S) {\n  s.log(1);\n  await s.boot();\n}\n")]).0, ["catch-dropped a.ts:3"]);
}
