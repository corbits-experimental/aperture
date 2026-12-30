//! What counts as a copy of a function, and what only has its shape.
mod common;
use common::*;

fn copied(files: &[(&str, &str)]) -> Vec<String> {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), files);
    let a = open(d.path());
    a.refresh().unwrap();
    let r = serde_json::to_value(a.analyze("clones", &Default::default()).unwrap()).unwrap();
    r["items"].as_array().unwrap().iter().map(|i| format!("{} = {}", i["label"].as_str().unwrap(), i["extra"]["copies"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect::<Vec<_>>().join(", "))).collect()
}
/// One case after another, from what to what.
fn table(name: &str, of: &str, rows: &[(&str, &str)]) -> String {
    format!("pub fn {name}(x: {of}) -> &'static str {{\n    match x {{\n{}    }}\n}}\n", rows.iter().map(|(a, b)| format!("        {of}::{a} => \"{b}\",\n")).collect::<String>())
}
#[test]
fn tables_of_other_things_are_no_copies() {
    let color = table("color", "Color", &[("Red", "red"), ("Green", "green"), ("Blue", "blue"), ("White", "white"), ("Black", "black"), ("Pink", "pink"), ("Gray", "gray"), ("Cyan", "cyan")]);
    let shape = table("shape", "Shape", &[("Disc", "disc"), ("Cube", "cube"), ("Cone", "cone"), ("Line", "line"), ("Ring", "ring"), ("Star", "star"), ("Wave", "wave"), ("Dot", "dot")]);
    // The same table twice, but for one row.
    let paint = table("paint", "Color", &[("Red", "red"), ("Green", "green"), ("Blue", "blue"), ("White", "white"), ("Black", "black"), ("Pink", "pink"), ("Gray", "grey"), ("Cyan", "cyan")]);
    assert_eq!(copied(&[("Cargo.toml", "[package]\nname = \"p\"\n"), ("src/lib.rs", &format!("{color}{shape}"))]), Vec::<String>::new());
    assert_eq!(copied(&[("Cargo.toml", "[package]\nname = \"p\"\n"), ("src/lib.rs", &format!("{color}{paint}"))]), ["color = paint"]);
    // So short that what is around the rows is half of it.
    let short = "pub struct Outcome; pub struct Takes;
impl Outcome { pub fn as_str(self) -> &'static str { match self { Outcome::Right => \"right\", Outcome::Guess => \"guess\", Outcome::Missing => \"missing\", Outcome::WrongGuess => \"wrong-guess\", Outcome::Wrong => \"wrong\" } } }
impl Takes { pub fn word(self) -> &'static str { match self { Takes::Text => \"text\", Takes::Path => \"a path\", Takes::Symbol => \"a symbol or file\", Takes::Revision => \"a revision\" } } }
";
    assert_eq!(copied(&[("Cargo.toml", "[package]\nname = \"p\"\n"), ("src/lib.rs", short)]), Vec::<String>::new());
}
#[test]
fn new_names_do_not_hide_a_copy() {
    let code = "export function total(orders, rate) {
  let sum = 0
  for (const order of orders) {
    if (order.paid && order.lines.length > 0) sum += order.lines.map(l => l.price * l.count).reduce((a, b) => a + b)
    else if (order.late) sum -= rate / 2
  }
  return Math.round(sum * (1 + rate))
}
";
    let other = ["total worth", "orders parcels", "order parcel", "rate share", "sum mass", "paid sent", "lines parts", "price weight", "count size", "late lost"].iter().fold(code.to_string(), |s, w| { let (a, b) = w.split_once(' ').unwrap(); s.replace(a, b) });
    assert_eq!(copied(&[("a.js", code), ("b.js", &other)]), ["total = worth"]);
}

/// Two handlers given to calls, as in claude-code-action's file server: each
/// does something of its own, and between that the same.
#[test]
fn a_passage_is_found_inside_functions_that_differ() {
    let same = |tree: &str| format!("    const ref = await fetch(`${{api}}/refs/${{branch}}`, {{ headers: {{ Accept: 'json', Authorization: token }} }})
    if (!ref.ok) throw new Error(`no reference: ${{ref.status}}`)
    const {tree} = await ref.json()
    const commit = await fetch(`${{api}}/commits/${{{tree}.sha}}`, {{ headers: {{ Accept: 'json', Authorization: token }} }})
    if (!commit.ok) throw new Error(`no commit: ${{commit.status}}`)
    const parent = await commit.json()
");
    let file = |tree: &str| format!("import {{ tool }} from './tool'\ntool('commit', async ({{ files, branch, token, api }}) => {{\n    const all = files.map(f => f.trim())\n{}    return all.concat(parent)\n}})\ntool('delete', async ({{ paths, branch, token, api }}) => {{\n    if (paths.length === 0) return 0\n{}    return paths.length - parent.size\n}})\n", same("tree"), same(tree));
    let ask = |text: &str, args: serde_json::Value| -> Vec<(u64, u64, u64)> {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), &[("server.ts", text), ("tool.ts", "export function tool(name: string, run: unknown) { return [name, run] }\n")]);
        let a = open(d.path());
        a.refresh().unwrap();
        let r = serde_json::to_value(a.analyze("copied-passages", args.as_object().unwrap()).unwrap()).unwrap();
        r["items"].as_array().unwrap().iter().map(|i| (i["at"]["line"].as_u64().unwrap(), i["extra"]["end_line"].as_u64().unwrap(), i["extra"]["copies"][0]["line"].as_u64().unwrap())).collect()
    };
    assert_eq!(ask(&file("tree"), serde_json::json!({})), [(4, 10, 14)], "up to `return`");
    // Another name: not the same text any more, but still the same shape.
    assert_eq!(ask(&file("root"), serde_json::json!({})), []);
    assert_eq!(ask(&file("root"), serde_json::json!({ "names": false })).len(), 1);
}
