//! What a file takes from others, and what it passes on.

use crate::nodes::*;
use aperture_model::{ImportFact, ImportMechanism::{self, *}, ImportedName, Span};
use aperture_module_api::tree_sitter::Node;
use aperture_syntax_kit::{self as kit, children, span};

pub fn read(n: Node, src: &str, out: &mut Vec<ImportFact>) {
    match n.kind() {
        "import_statement" => out.extend(import(n, src)),
        "export_statement" => out.extend(export(n, src)),
        "assignment_expression" => assignment(n, src, out),
        "call_expression" => out.extend(call(n, src)),
        _ => {}
    }
}

fn own(n: Node, src: &str) -> String { kit::text(n, src).to_string() }
fn named(name: impl Into<String>, alias: impl Into<String>) -> ImportedName { ImportedName { name: name.into(), alias: alias.into() } }
/// What another file can take from here is `exported`.
fn fact(specifier: impl Into<String>, mechanism: ImportMechanism, names: Vec<ImportedName>, span: Span, exported: bool) -> ImportFact {
    ImportFact { specifier: specifier.into(), mechanism, names, span, in_def: None, exported, public: exported, hidden: false }
}
fn is_type(n: Node) -> bool { (0..n.child_count()).filter_map(|i| n.child(i)).any(|c| c.kind() == "type") }
fn source(n: Node, src: &str) -> Option<String> { n.child_by_field_name("source").map(|s| unquote(kit::text(s, src)).to_string()) }

fn import(n: Node, src: &str) -> Option<ImportFact> {
    if let Some(c) = children(n).find(|c| c.kind() == "import_require_clause") {
        let id = children(c).find(|c| c.kind() == "identifier").map(|c| own(c, src)).unwrap_or_default();
        return Some(fact(source(c, src)?, Require, vec![named("*", id)], span(n), false));
    }
    let (mut names, mut all_types) = (vec![], true);
    for c in children(n).filter(|c| c.kind() == "import_clause").flat_map(children) {
        match c.kind() {
            "identifier" => { all_types = false; names.push(named("default", own(c, src))) }
            "namespace_import" => { all_types = false; names.push(named("*", children(c).next().map(|x| own(x, src)).unwrap_or_default())) }
            "named_imports" => for s in children(c).filter(|s| s.kind() == "import_specifier") {
                all_types &= is_type(s);
                let name = s.child_by_field_name("name").map(|x| unquote(kit::text(x, src))).unwrap_or_default();
                names.push(named(name, s.child_by_field_name("alias").map_or(name, |x| kit::text(x, src))));
            },
            _ => {}
        }
    }
    let types = is_type(n) || all_types && !names.is_empty();
    Some(fact(source(n, src)?, if types { TypeOnly } else { Static }, names, span(n), false))
}

fn export(n: Node, src: &str) -> Option<ImportFact> {
    let clause = children(n).find(|c| c.kind() == "export_clause");
    let mut names: Vec<ImportedName> = clause.into_iter().flat_map(children).filter(|s| s.kind() == "export_specifier").map(|s| {
        let name = s.child_by_field_name("name").map_or("", |x| kit::text(x, src));
        named(name, s.child_by_field_name("alias").map_or(name, |x| kit::text(x, src)))
    }).collect();
    let mut from = String::new();
    if let Some(s) = source(n, src) {
        from = s;
        if let Some(ns) = children(n).find(|c| c.kind() == "namespace_export") { names.push(named("*", children(ns).next().map(|x| own(x, src)).unwrap_or_default())); }
        else if clause.is_none() { names.push(named("*", "")); }
    // `export { a, b as c }` passes on this file's own names, as do
    // `export = foo;` and `export default foo;`.
    } else if clause.is_none() {
        let (value, alias) = if n.child(1).is_some_and(|c| c.kind() == "=") { (n.named_child(0), WHOLE) } else { (n.child_by_field_name("value"), "default") };
        names.push(named(own(value.filter(|v| v.kind() == "identifier")?, src), alias));
    }
    Some(fact(from, ReExport, names, span(n), true))
}

/// CommonJS: a list of this file's own names, as in `export { a }`.
fn assignment(n: Node, src: &str, out: &mut Vec<ImportFact>) {
    let (Some(left), Some(mut right)) = (n.child_by_field_name("left"), n.child_by_field_name("right")) else { return };
    let Some(alias) = exports(left, src).filter(|_| top_level(n)) else { return };
    while right.kind() == "assignment_expression" { let Some(r) = right.child_by_field_name("right") else { return }; right = r; }
    // Each covers only the name, so that the code around stays visible.
    let mut pass = |name: String, alias: &str, at: Node| out.push(fact("", ReExport, vec![named(name, alias)], span(at), true));
    // `const app = module.exports = {}`.
    let mut up = n.parent();
    while let Some(x) = up.filter(|x| x.kind() == "assignment_expression") { up = x.parent(); }
    if alias == WHOLE && let Some(b) = up.filter(|d| d.kind() == "variable_declarator").and_then(|d| d.child_by_field_name("name")).filter(|b| b.kind() == "identifier") { return pass(own(b, src), alias, left); }
    match right.kind() {
        "identifier" => pass(own(right, src), alias, right),
        "object" if alias == WHOLE => for c in children(right) { match c.kind() {
            "shorthand_property_identifier" => pass(own(c, src), kit::text(c, src), c),
            "pair" => if let (Some(k), Some(v)) = (c.child_by_field_name("key"), c.child_by_field_name("value").filter(|v| v.kind() == "identifier")) { pass(own(v, src), unquote(kit::text(k, src)), v) },
            _ => {}
        } },
        _ => if let Some(f) = function_in(right, src).filter(|_| alias == WHOLE) { pass(f.child_by_field_name("name").map_or_else(|| "exports".into(), |x| own(x, src)), alias, left) },
    }
}

/// `require("a")` and `import("a")`.
fn call(n: Node, src: &str) -> Option<ImportFact> {
    let mechanism = match kit::text(n.child_by_field_name("function")?, src) { "import" => Dynamic, "require" => Require, _ => return None };
    let arg = n.child_by_field_name("arguments")?.named_child(0).filter(|a| a.kind() == "string")?;
    let specifier = unquote(kit::text(arg, src));
    let mut up = n.parent();
    while let Some(x) = up.filter(|x| matches!(x.kind(), "await_expression" | "parenthesized_expression" | "as_expression")) { up = x.parent(); }
    // `require("a").b`, and `import("./a").B` as a type: one thing of it.
    let of = up.filter(|x| x.kind() == "member_expression").and_then(|x| x.child_by_field_name("property")).filter(|p| mechanism == Require || n.parent() == up && !matches!(kit::text(*p, src), "then" | "catch" | "finally"));
    if of.is_some() { up = up.and_then(|x| x.parent()); }
    let part = of.map_or("*", |p| kit::text(p, src));
    let passed = passed_on(up, part, src);
    if !passed.is_empty() { return Some(fact(specifier, ReExport, passed.into_iter().map(|a| named(part, a)).collect(), span(arg), true)); }
    // Before it is waited for it is a promise, whatever its name.
    let promise = up.filter(|p| mechanism == Dynamic && n.parent() == up && p.child_by_field_name("name").is_some_and(|b| b.kind() == "identifier"));
    let mut names = up.filter(|p| p.kind() == "variable_declarator" && promise.is_none()).and_then(|d| d.child_by_field_name("name")).map_or(vec![], |b| taken(b, part, src));
    if names.is_empty() && mechanism == Dynamic && part == "*" && up.is_some_and(|x| x.kind() == "member_expression" || promise.is_some()) { names.push(named(part, kit::types::brought(n.start_byte()))); }
    // `run(require("a").b)`: used without a name of its own.
    if names.is_empty() && part != "*" { names.push(named(part, "")); }
    // Cover only the specifier and that, so other identifiers stay visible.
    Some(fact(specifier, mechanism, names, Span::new(arg.start_byte(), of.unwrap_or(arg).end_byte()), false))
}
/// Under which names `up` exports `part` of what it is given:
/// `module.exports = require("a")`, or in it
/// `{ a: require("a"), ...require("b") }`.
fn passed_on<'s>(up: Option<Node>, part: &str, src: &'s str) -> Vec<&'s str> {
    let Some(x) = up else { return vec![] };
    let to = |a: Node| a.child_by_field_name("left").and_then(|l| exports(l, src));
    let whole = || x.parent().filter(|o| o.kind() == "object").and_then(|o| o.parent()).is_some_and(|a| a.kind() == "assignment_expression" && to(a) == Some(WHOLE) && top_level(a));
    match x.kind() {
        "assignment_expression" if top_level(x) => match to(x) { Some(WHOLE) if part == "*" => vec![WHOLE, ""], n => n.into_iter().collect() },
        "pair" if whole() => x.child_by_field_name("key").map(|k| unquote(kit::text(k, src))).into_iter().collect(),
        "spread_element" if whole() => vec![""],
        _ => vec![],
    }
}
/// The names that `const NAME = require("a")` gives to `part` of it.
fn taken(name: Node, part: &str, src: &str) -> Vec<ImportedName> {
    match name.kind() {
        "identifier" => vec![named(part, kit::text(name, src))],
        "object_pattern" if part == "*" => children(name).filter_map(|c| match c.kind() {
            "shorthand_property_identifier_pattern" => Some(named(kit::text(c, src), kit::text(c, src))),
            "pair_pattern" => Some(named(kit::text(c.child_by_field_name("key")?, src), kit::text(c.child_by_field_name("value")?, src))),
            _ => None,
        }).collect(),
        _ => vec![],
    }
}
