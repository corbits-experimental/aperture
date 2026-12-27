//! What the large trial showed to be wrong, each on the smallest code that
//! shows it.
use aperture_lib::model::*;
use aperture_lib::{Aperture, Options};
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

const FILES: &[(&str, &str)] = &[
    ("src/walk.ts", "export async function appFiles(folder: string) {
  const found: string[] = [];
  const walk = async (dir: string): Promise<void> => {
    await Promise.all([dir].map((d) => walk(d)));
    found.push(dir);
  };
  await walk(folder);
  return found;
}
export async function other() { return Promise.resolve(1); }
"),
    ("src/secrets.ts", "function refuse(why: string) { return { ok: false, why }; }
export function createSecrets(open: boolean) {
  return {
    async resolve(handle: string) { return open ? handle : refuse(\"closed\"); },
    seal(handle: string) { return refuse(handle); },
  };
}
"),
    ("src/index.ts", "export { duplicate, used } from \"./questions\";\nexport { Stream } from \"./stream\";\n"),
    ("src/questions.ts", "export const duplicate = (v: string[]) => v.length > 1;\nexport function used() { return 1; }\n"),
    ("src/model.ts", "import { used } from \"./index\";
import { Stream } from \"./stream\";
import { wording } from \"./wording\";
export function text(name: string) { return wording.attach.duplicate(name) + used(); }
export function open() { return new Stream(\"a\"); }
"),
    ("src/wording.ts", "export const wording = { attach: { duplicate: (n: string) => n } };\n"),
    ("src/stream.ts", "export class Stream {
  constructor(readonly id: string) {}
}
"),
    ("src/wide.ts", "export function wide(a: number, b: number) {
  const inner = [a, b].map((x, i, all) => x + i + all.length);
  return inner;
}
"),
    ("src/one.ts", "function failed(e: unknown) {\n  // why\n  return { ok: false, e };\n}\nexport const a = failed(1);\n"),
    ("src/two.ts", "function failed(e: unknown): object {\n  return {\n    ok: false,\n    e };\n}\nexport const b = failed(2);\n"),
    ("src/three.ts", "function failed(e: unknown) { return { ok: true, e }; }\nexport const c = failed(3);\n"),
];
fn git(root: &Path, who: &str, args: &[&str]) {
    let mail = format!("user.email={who}@example.com");
    let o = Command::new("git").current_dir(root).args(["-c", &format!("user.name={who}"), "-c", &mail, "-c", "commit.gpgsign=false", "-c", "maintenance.auto=false"]).args(args).output().unwrap();
    assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
}
fn project() -> &'static (tempfile::TempDir, Aperture) {
    static P: OnceLock<(tempfile::TempDir, Aperture)> = OnceLock::new();
    P.get_or_init(|| {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        std::fs::create_dir(r.join("src")).unwrap();
        for (p, t) in FILES { std::fs::write(r.join(p), t).unwrap(); }
        git(r, "ann", &["init", "-q", "-b", "main"]);
        git(r, "ann", &["add", "-A"]);
        git(r, "ann", &["commit", "-q", "-m", "start"]);
        // Two people's work comes in with one merge.
        git(r, "ann", &["checkout", "-q", "-b", "side"]);
        for (who, n) in [("bob", 1), ("bob", 2), ("cat", 3)] {
            std::fs::write(r.join("src/wide.ts"), format!("{}// {n}\n", FILES[7].1)).unwrap();
            git(r, who, &["commit", "-qam", &format!("fix: wide {n}")]);
        }
        git(r, "ann", &["checkout", "-q", "main"]);
        git(r, "ann", &["merge", "-q", "--no-ff", "-m", "Merge side", "side"]);
        let ap = Aperture::open(r, Options { ephemeral: true, ..Default::default() }).unwrap();
        ap.refresh().unwrap();
        (d, ap)
    })
}
fn report(q: &str, more: serde_json::Value) -> Result<Report> {
    let mut p = serde_json::json!({ "query": q });
    p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    project().1.analyze("ask", p.as_object().unwrap())
}
#[track_caller]
fn asks(q: &str, want: &[&str]) {
    let r = report(q, serde_json::json!({})).unwrap_or_else(|e| panic!("{q}\n{e}"));
    let Shape::Table { rows, .. } = r.shape else { panic!() };
    let mut got: Vec<String> = rows.iter().map(|r| r.iter().map(|v| v.as_str().map_or(v.to_string(), str::to_string)).collect::<Vec<_>>().join(" ")).collect();
    got.sort();
    assert_eq!(got, want, "{q}");
}

#[test]
fn a_local_function_is_seen_to_call_itself() {
    asks("find functions f where f calls f show f.qname", &["appFiles.walk"]);
    asks("find anything g where g calls \"walk\" show g.name", &["appFiles", "walk"]);
}
#[test]
fn methods_of_an_object_are_functions() {
    asks("find anything g where g calls \"refuse\" show g.qname, g.kind", &["createSecrets.resolve method", "createSecrets.seal method"]);
    // `Promise.resolve` is not one of ours; who gets the object may call it.
    asks("find anything g where g calls \"resolve\" show g.name", &["createSecrets possibly"]);
}
#[test]
fn offering_something_on_does_not_use_it() {
    asks("find functions f where f in \"src/questions.ts\" and nothing uses f show f.name, f.reexported", &["duplicate true"]);
    asks("find functions f where f in \"src/questions.ts\" show f.name, count(anything g where g uses f)", &["duplicate 0", "used 1"]);
}
#[test]
fn making_a_thing_runs_its_constructor() { asks("find anything g where g calls (functions f where f.kind = \"constructor\") show g.name", &["open"]); }
#[test]
fn parameters_of_inner_functions_are_in_it_but_not_its_own() {
    asks("find functions f where f.name = \"wide\" show f.name, count(parameters p where p in f), f.parameters", &["wide 5 2"]);
    asks("find functions f where f.name = \"wide\" and f.parameters = 2 show f.name", &["wide"]);
}
#[test]
fn bodies_can_be_compared() {
    asks("find functions f, g where f.name = g.name and f.body = g.body and f.path < g.path show f, g", &["failed src/one.ts:1 failed src/two.ts:1"]);
    asks("find functions f group by f.name, f.body having count > 1 show f.name, count", &["failed 2"]);
}
#[test]
fn every_commit_counts_for_whoever_wrote_it() {
    asks("find commits c where c touches \"src/wide.ts\" group by c.author show c.author, count", &["ann 1", "bob 2", "cat 1"]);
    asks("find commits c where c.is_merge show c.message", &["Merge side"]);
    asks("find commits c where c touches \"src/wide.ts\" and c.is_fix show c.message", &["fix: wide 1", "fix: wide 2", "fix: wide 3"]);
}
#[test]
fn history_that_was_cut_short_says_so() {
    let say = |n: u64| report("find commits c show c.message", serde_json::json!({ "commits": n })).unwrap().notes.join(" ");
    assert!(say(2).contains("the last 2 commits"), "{}", say(2));
    assert!(!say(100).contains("commits"), "{}", say(100));
}
#[test]
fn a_bare_word_means_what_belongs_to_the_row() {
    asks("find `refuse($_)` x show x.line, x.function", &["4 createSecrets.resolve", "5 createSecrets.seal"]);
    asks("find files f where f in \"src/secrets.ts\" show count(functions g where g in f)", &["4"]);
    for (q, say) in [("find functions f show f.name, comments", "alone means all in the project"), ("find commits c where count(types) > 1", "alone means all in the project"), ("find functions f, g where f calls g show count(parameters)", "alone means all in the project")] {
        let e = report(q, serde_json::json!({})).err().unwrap_or_else(|| panic!("{q}")).to_string();
        assert!(e.contains(say), "{q}\n{e}");
    }
}
/// `x.function` is a thing, and has all that a function has.
#[test]
fn what_a_thing_stands_in_can_be_asked_further() {
    asks("find `refuse($_)` x show x.function.lines, x.function.file.lines", &["1 7", "1 7"]);
    asks("find comments c where c.function.name = \"failed\" show c.function.lines", &["4"]);
    asks("find functions f where f.function.name = \"appFiles\" show f.name, f.function.name", &["walk appFiles"]);
    asks("find `walk($_)` x where x.function.function.name = \"appFiles\" show x.line", &["4"]);
    asks("find `refuse($_)` x where nothing calls x.function show x.line", &["4 possibly", "5 possibly"]);
    asks("find `new Stream($_)` x where x.file imports \"src/wording.ts\" show x.line", &["5"]);
    for q in ["find people p where p.function.lines > 1", "find directories d where d.file.lines > 1"] { let e = report(q, serde_json::json!({})).err().unwrap_or_else(|| panic!("{q}")).to_string(); assert!(e.contains("stands in no"), "{q}\n{e}"); }
}
/// Two functions of one name are two, wherever a thing says what it is in.
#[test]
fn functions_of_one_name_are_not_mixed_up() {
    asks("find `return { ok: $_, e }` x, `return { ok: $_, e }` y where x.function = y.function and x != y show x.file", &[]);
    asks("find `return { ok: $_, e }` x group by x.function", &["failed src/one.ts:1 1", "failed src/three.ts:1 1", "failed src/two.ts:1 1"]);
    asks("find `return { ok: $_, e }` x where x.function = \"failed\" show x.path", &["src/one.ts", "src/three.ts", "src/two.ts"]);
    asks("find `return { ok: $_, e }` x, functions f where x.function = f and f in \"src/one.ts\" show f.name", &["failed"]);
    asks("find functions f, g where f.function = g show f.name, g.name", &["resolve createSecrets", "seal createSecrets", "walk appFiles"]);
}
/// Whoever calls anything in a file or directory calls the file or directory.
#[test]
fn a_place_can_be_called_and_used() {
    asks("find anything g where g calls \"src/stream.ts\" show g.name", &["open"]);
    asks("find functions f where f uses \"src/index.ts\" or f uses \"src/questions.ts\" show f.name", &["text"]);
    asks("find functions f where f uses \"src/stream.ts\" show f.name", &["open"]);
}
/// A file takes its history along when it moves; a directory keeps its own.
#[test]
fn a_directory_was_touched_by_what_changed_in_it() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    let text = "export function moved() {\n  const a = 1;\n  const b = 2;\n  return a + b;\n}\n";
    for p in ["src/old", "src/new"] { std::fs::create_dir_all(r.join(p)).unwrap(); }
    std::fs::write(r.join("src/old/moved.ts"), text).unwrap();
    std::fs::write(r.join("src/old/stays.ts"), "export const x = 1;\n").unwrap();
    std::fs::write(r.join("src/new/gone.ts"), "export const y = 1;\n").unwrap();
    git(r, "ann", &["init", "-q", "-b", "main"]);
    git(r, "ann", &["add", "-A"]);
    git(r, "ann", &["commit", "-q", "-m", "start"]);
    std::fs::write(r.join("src/old/moved.ts"), format!("{text}// 1\n")).unwrap();
    git(r, "ann", &["commit", "-qam", "edit in old"]);
    std::fs::write(r.join("src/new/gone.ts"), "export const y = 2;\n").unwrap();
    git(r, "ann", &["commit", "-qam", "edit what goes"]);
    git(r, "ann", &["mv", "src/old/moved.ts", "src/new/moved.ts"]);
    git(r, "ann", &["rm", "-q", "src/new/gone.ts"]);
    git(r, "ann", &["commit", "-qam", "move"]);
    let ap = Aperture::open(r, Options { ephemeral: true, ..Default::default() }).unwrap();
    ap.refresh().unwrap();
    let ask = |what: &str| {
        let q = serde_json::json!({ "query": format!("find commits c where c touches \"{what}\" show c.message") });
        let Shape::Table { rows, .. } = ap.analyze("ask", q.as_object().unwrap()).unwrap().shape else { panic!() };
        let mut v: Vec<String> = rows.iter().map(|r| r[0].as_str().unwrap().to_string()).collect();
        v.sort();
        v
    };
    assert_eq!(ask("src/new/moved.ts"), ["edit in old", "move", "start"]);
    assert_eq!(ask("src/new"), ["edit what goes", "move", "start"]);
    assert_eq!(ask("src/old"), ["edit in old", "move", "start"]);
    // A pattern of names says so where files could be meant, and what to write for them.
    let run = |q: &str| ap.analyze("ask", serde_json::json!({ "query": q }).as_object().unwrap());
    let notes = |q: &str| run(q).unwrap().notes.join("\n");
    std::fs::write(r.join("src/new/named.ts"), "export function movedBy() { return 1; }\n").unwrap();
    git(r, "ann", &["add", "-A"]);
    git(r, "ann", &["commit", "-qm", "named"]);
    ap.refresh().unwrap();
    assert!(notes("find commits c where c touches \"moved*\"").contains("For the 1 file that it fits, write \"**/moved*\""));
    assert_eq!(ask("**/moved*"), ["edit in old", "move", "start"]);
    assert!(!notes("find functions f where f calls \"moved*\"").contains("fits"), "only code is called");
    // A commit has a name, and stands in no file.
    assert!(run("find commits c show c.file.path").unwrap_err().to_string().contains("stands in no file"));
    assert!(run("find commits c show c.hash").unwrap_err().to_string().contains("show c.name"));
}

/// What moved is neither gone nor new, however much was done to it, and what
/// was measured of it before is still known.
#[test]
fn moves_are_followed_between_versions() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    let git = |a: &[&str]| assert!(Command::new("git").args(["-c", "user.name=a", "-c", "user.email=a@b", "-c", "commit.gpgsign=false", "-c", "maintenance.auto=false"]).args(a).current_dir(r).output().unwrap().status.success());
    let write = |p: &str, t: &str| { let p = r.join(p); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, t).unwrap(); };
    let long = |extra: &str| format!("export function long(a: number[]) {{\n  let total = 0;\n  for (const x of a) {{ if (x > 1) {{ total += x; }} }}\n{extra}  console.log(total, a.length, a[0]);\n  return total;\n}}\n");
    write("src/a.ts", &format!("export const tiny = () => 1;\n{}export function lost() {{ return [1, 2, 3].map((x) => x + 4); }}\n", long("")));
    write("src/whole.ts", "export function whole() { return tinyThing(); }\nfunction tinyThing() { return 1; }\n");
    git(&["init", "-q"]);
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "one"]);
    git(&["tag", "v1"]);
    std::fs::remove_file(r.join("src/a.ts")).unwrap();
    write("src/new/b.ts", &format!("export const tiny = () => 1;\n{}export function fresh() {{ return \"entirely other text\".split(\" \"); }}\n", long("  while (total > 9) { total -= 1; }\n")));
    std::fs::rename(r.join("src/whole.ts"), r.join("src/new/whole.ts")).unwrap();
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "two"]);
    let a = Aperture::open(r, Options { ephemeral: true, ..Default::default() }).unwrap();
    a.refresh().unwrap();
    let ask = |q: &str| -> Vec<String> {
        let Shape::Table { rows, .. } = a.analyze("ask", serde_json::json!({ "query": q }).as_object().unwrap()).unwrap().shape else { panic!() };
        let mut v: Vec<String> = rows.iter().map(|r| r.iter().map(|v| v.as_str().map_or(v.to_string(), str::to_string)).collect::<Vec<_>>().join(" ")).collect();
        v.sort();
        v
    };
    assert_eq!(ask("find functions f gone since \"v1\" show f.name"), ["lost"]);
    assert_eq!(ask("find functions f new since \"v1\" show f.name"), ["fresh"]);
    assert_eq!(ask("find functions f where f.cognitive at \"v1\" < f.cognitive show f.name, f.cognitive at \"v1\""), ["long 3"]);
    assert_eq!(ask("find functions f where f.lines at \"v1\" < f.lines show f.name, f.lines at \"v1\", f.lines"), ["long 6 7"]);
    // Where it was, also of what a file that moved took along.
    assert_eq!(ask("find functions f where f.path != f.path at \"v1\" show f.name, f.path at \"v1\", f.directory at \"v1\""), ["long src/a.ts src", "tiny src/a.ts src", "tinyThing src/whole.ts src", "whole src/whole.ts src"]);
    assert_eq!(ask("find files f where f.directory != f.directory at \"v1\" show f.path, f.path at \"v1\""), ["src/new/b.ts src/a.ts", "src/new/whole.ts src/whole.ts"]);
}
