//! What nodes of the syntax tree mean, for definitions and imports alike.

use aperture_module_api::tree_sitter::Node;
use aperture_syntax_kit::{self as kit, Path, ancestor, children};

pub const FUNCTIONS: &[&str] = &["function_declaration", "function_expression", "arrow_function", "method_definition", "generator_function_declaration", "generator_function"];
pub const FN_VALUES: [&str; 4] = ["arrow_function", "function_expression", "generator_function", "class"];
/// What gives back the function that it is given, or one that runs it.
pub const WRAPPERS: [&str; 8] = ["forwardRef", "memo", "useCallback", "useEffectEvent", "observer", "cache", "debounce", "throttle"];
/// The function that a name stands for: one written here, or one in a wrapper,
/// as in `const Button = memo(forwardRef(function Button() {}))`.
pub fn function_in<'t>(v: Node<'t>, src: &str) -> Option<Node<'t>> {
    if FN_VALUES.contains(&v.kind()) { return Some(v); }
    if v.kind() != "call_expression" { return None; }
    let callee = kit::text(v.child_by_field_name("function")?, src);
    if !WRAPPERS.contains(&callee.rsplit('.').next()?) { return None; }
    function_in(v.child_by_field_name("arguments")?.named_child(0)?, src)
}
pub fn exported_outer<'t>(at: Path<'_, 't>, n: Node<'t>) -> (Node<'t>, bool) {
    match at.parent(n) {
        Some(p) if p.kind() == "export_statement" => (p, true),
        Some(p) if p.kind() == "ambient_declaration" => { let (o, e) = exported_outer(at, p); (o, e) }
        _ => (n, false),
    }
}
/// Whether an object written here is what a constant of the module holds or
/// what a function gives back, or a part of that.
pub fn kept<'t>(at: Path<'_, 't>, n: Node<'t>) -> bool {
    let (mut c, mut p) = (n, at.parent(n));
    while let Some(x) = p {
        match x.kind() {
            "object" | "pair" | "parenthesized_expression" | "as_expression" | "satisfies_expression" => {}
            "variable_declarator" => return at_module_level(at, x),
            "return_statement" => return true,
            "arrow_function" => return x.child_by_field_name("body") == Some(c),
            _ => return false,
        }
        (c, p) = (x, at.parent(x));
    }
    false
}
/// What a module gives to `require` as a whole: by this name TypeScript knows
/// what `module.exports = x` assigns, too.
pub const WHOLE: &str = "export=";
/// The name under which CommonJS code exports what it assigns to `left`:
/// `exports.a`, or `WHOLE` for `module.exports`.
pub fn exports<'s>(left: Node, src: &'s str) -> Option<&'s str> {
    if !matches!(left.kind(), "member_expression" | "identifier") { return None; }
    let t = kit::text(left, src);
    if matches!(t, "module.exports" | "exports") { return Some(WHOLE); }
    t.strip_prefix("module.exports.").or_else(|| t.strip_prefix("exports.")).filter(|n| n.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$'))
}
/// The same for an object's property, if that object is all of the exports.
pub fn in_exports<'t>(at: Path<'_, 't>, pair: Node<'t>, src: &str) -> bool {
    let up = |n: Option<Node<'t>>, kind| n.and_then(|n| at.parent(n)).filter(|p| p.kind() == kind);
    up(up(Some(pair), "object"), "assignment_expression").is_some_and(|a| a.child_by_field_name("left").and_then(|l| exports(l, src)) == Some(WHOLE) && !in_function(at, a))
}
pub fn in_function<'t>(at: Path<'_, 't>, n: Node<'t>) -> bool { ancestor(at, n, FUNCTIONS).is_some() }
/// `require("a")` or `require("a").b`, which stands for something of a module.
pub fn is_module(mut v: Node, src: &str) -> bool {
    if v.kind() == "member_expression" { let Some(o) = v.child_by_field_name("object") else { return false }; v = o; }
    v.kind() == "call_expression" && v.child_by_field_name("function").is_some_and(|f| kit::text(f, src) == "require") && v.child_by_field_name("arguments").and_then(|a| a.named_child(0)).is_some_and(|a| a.kind() == "string")
}
/// `const { a } = require("b")`: an import, whose names are defined elsewhere.
pub fn takes_module(declarator: Node, src: &str) -> bool {
    declarator.child_by_field_name("value").map(|v| kit::text(v, src)).is_some_and(|t| t.starts_with("require(") || t.starts_with("await import("))
}
pub fn at_module_level<'t>(at: Path<'_, 't>, n: Node<'t>) -> bool {
    let mut p = at.parent(n);
    while let Some(x) = p {
        match x.kind() {
            "program" | "internal_module" | "module" => return true,
            "export_statement" | "ambient_declaration" | "lexical_declaration" | "variable_declaration" => {}
            "statement_block" if at.parent(x).is_some_and(|g| matches!(g.kind(), "internal_module" | "module" | "ambient_declaration")) => {}
            _ => return false,
        }
        p = at.parent(x);
    }
    false
}
/// Is this run when the module is, and not by a function of it?
pub fn top_level(n: Node) -> bool { let mut p = n.parent(); while let Some(x) = p { if FUNCTIONS.contains(&x.kind()) { return false; } p = x.parent(); } true }
pub fn unquote(s: &str) -> &str { s.trim_matches(['"', '\'', '`']) }

/// The names that a pattern binds. Defaults, computed keys and types inside it
/// are uses.
pub fn bound<'t>(p: Node<'t>, out: &mut Vec<Node<'t>>) {
    if matches!(p.kind(), "identifier" | "shorthand_property_identifier_pattern" | "type_identifier") { out.push(p); }
    let used = |c: &Node| matches!(p.kind(), "assignment_pattern" | "object_assignment_pattern") && p.child_by_field_name("right").is_some_and(|r| r.id() == c.id()) || matches!(c.kind(), "computed_property_name" | "type_annotation");
    for c in children(p).filter(|c| !used(c)) { bound(c, out); }
}
