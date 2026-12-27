//! What a file defines.

use crate::nodes::*;
use aperture_model::SymbolKind::{self, *};
use aperture_module_api::tree_sitter::Node;
use aperture_syntax_kit::{self as kit, Def, Path, ancestor, children};

const DEF_NODES: &[&str] = &[
    "assignment_expression",
    "required_parameter", "optional_parameter", "pair", "shorthand_property_identifier", "shorthand_property_identifier_pattern", "object_assignment_pattern",
    "function_declaration", "generator_function_declaration", "function_signature", "class_declaration", "abstract_class_declaration", "interface_declaration",
    "type_alias_declaration", "enum_declaration", "internal_module", "module", "enum_assignment", "property_identifier", "method_definition", "method_signature",
    "abstract_method_signature", "public_field_definition", "field_definition", "property_signature", "variable_declarator", "function_expression", "arrow_function", "class",
    "generator_function", "ambient_declaration",
];

pub fn read<'t>(at: Path<'_, 't>, n: Node<'t>, src: &str, parent: Option<SymbolKind>, out: &mut Vec<Def<'t>>) {
    // Finding a parent walks down from the root, so skip the many nodes that cannot match.
    if !DEF_NODES.contains(&n.kind()) { return; }
    let (outer, exported) = exported_outer(at, n);
    let default = outer.kind() == "export_statement";
    let declared = |kind| Some(Def::new(kind, n.child_by_field_name("name")?, outer, exported).of(Some(n)));
    out.extend(match n.kind() {
        "function_declaration" | "generator_function_declaration" | "function_signature" => declared(Function),
        "class_declaration" | "abstract_class_declaration" => declared(Class),
        "interface_declaration" => declared(Interface),
        "type_alias_declaration" => declared(TypeAlias),
        "enum_declaration" => declared(Enum),
        "internal_module" | "module" => declared(Module).map(|d| namespace(at, d)),
        "enum_assignment" => n.child_by_field_name("name").map(|name| Def::new(EnumMember, name, n, true)),
        "property_identifier" if at.parent(n).is_some_and(|p| p.kind() == "enum_body") => Some(Def::new(EnumMember, n, n, true)),
        "method_definition" | "method_signature" | "abstract_method_signature" => method(at, n, src),
        "public_field_definition" | "field_definition" | "property_signature" if parent.is_some() => field(n, src),
        "required_parameter" | "optional_parameter" => parameter_property(at, n, src),
        "pair" => pair(at, n, src, parent),
        "assignment_expression" => assigned(at, n, src),
        "shorthand_property_identifier" if parent.is_some() && kept(at, n) => Some(Def::new(Property, n, n, false)),
        "shorthand_property_identifier_pattern" => destructured(at, n, src),
        "variable_declarator" => return variable(at, n, src, out),
        "function_expression" | "arrow_function" | "class" if default && n.child_by_field_name("name").is_none() => by_default(n, outer),
        "function_expression" if !default => named_expression(at, n, src),
        _ => None,
    });
}

fn restricted(n: Node, src: &str) -> bool { children(n).any(|c| c.kind() == "accessibility_modifier" && kit::text(c, src) != "public") }
fn is_const(declaration: Node) -> bool { declaration.child(0).is_some_and(|c| c.kind() == "const") }

fn namespace<'t>(at: Path<'_, 't>, d: Def<'t>) -> Def<'t> {
    let outer = match at.parent(d.outer) { Some(p) if p.kind() == "expression_statement" => exported_outer(at, p).0, _ => d.outer };
    Def { outer, exported: d.exported || outer.kind() == "export_statement", ..d }
}
fn method<'t>(at: Path<'_, 't>, n: Node<'t>, src: &str) -> Option<Def<'t>> {
    let name = n.child_by_field_name("name")?;
    let t = kit::text(name, src);
    // A method of an object goes wherever the object goes.
    let private = at.parent(n).is_some_and(|p| p.kind() == "object") && !in_exports(at, n, src) || t.starts_with('#') || restricted(n, src);
    Some(Def::new(if t == "constructor" { Constructor } else { Method }, name, n, !private).of(Some(n)))
}
/// Of a class, or of an object that is written out: what has a function for a
/// value is a method.
fn part<'t>(name: Node<'t>, n: Node<'t>, value: Option<Node<'t>>, exported: bool) -> Def<'t> {
    Def::new(if value.is_some() { Method } else { Property }, name, n, exported).of(value)
}
fn field<'t>(n: Node<'t>, src: &str) -> Option<Def<'t>> {
    let name = n.child_by_field_name("name").or_else(|| n.child_by_field_name("property"))?;
    Some(part(name, n, n.child_by_field_name("value").and_then(|v| function_in(v, src)), !restricted(n, src)))
}
/// `constructor(private db: Db)` makes a field of the class.
fn parameter_property<'t>(at: Path<'_, 't>, n: Node<'t>, src: &str) -> Option<Def<'t>> {
    let makes = children(n).any(|c| matches!(c.kind(), "accessibility_modifier" | "override_modifier" | "readonly")) || n.child(0).is_some_and(|c| c.kind() == "readonly");
    let name = n.child_by_field_name("pattern").filter(|x| makes && x.kind() == "identifier")?;
    let class = ancestor(at, n, &["class_declaration", "abstract_class_declaration", "class"]).and_then(|c| c.child_by_field_name("name")).map(|c| kit::text(c, src).to_string());
    Some(Def::new(Property, name, n, !restricted(n, src)).owned_by(class))
}
/// The parts of an object that a constant holds or a function gives back are
/// asked for by name elsewhere.
fn pair<'t>(at: Path<'_, 't>, n: Node<'t>, src: &str, parent: Option<SymbolKind>) -> Option<Def<'t>> {
    let name = n.child_by_field_name("key").filter(|k| k.kind() == "property_identifier")?;
    let f = n.child_by_field_name("value").and_then(|v| function_in(v, src));
    if f.is_some() && parent.is_none() && in_exports(at, n, src) { return Some(Def::new(Function, name, n, true).of(f)); }
    (parent.is_some() && kept(at, n)).then(|| part(name, n, f, false))
}
/// `exports.a = function () {}` and `module.exports = class A {}`.
fn assigned<'t>(at: Path<'_, 't>, n: Node<'t>, src: &str) -> Option<Def<'t>> {
    let (left, right) = (n.child_by_field_name("left")?, n.child_by_field_name("right")?);
    if in_function(at, n) { return None; }
    let f = function_in(right, src);
    let Some(exported) = exports(left, src) else { return attached(n, left, f, src) };
    // What only passes on something that has its own place is no definition.
    if f.is_none() && (exported == WHOLE || is_module(right, src) || matches!(right.kind(), "identifier" | "member_expression" | "assignment_expression")) { return None; }
    let own = f.and_then(|f| f.child_by_field_name("name")).filter(|_| exported == WHOLE);
    let name = own.or_else(|| left.child_by_field_name("property"))?;
    Some(Def::new(kind_of(f, Constant), name, n, true).of(f))
}
/// `app.use = function () {}`, `Cart.prototype.add = function () {}`.
fn attached<'t>(n: Node<'t>, left: Node<'t>, f: Option<Node<'t>>, src: &str) -> Option<Def<'t>> {
    let name = left.child_by_field_name("property").filter(|p| p.kind() == "property_identifier")?;
    let of = kit::text(left.child_by_field_name("object")?, src);
    // `Cart.prototype.add = add` gives it a part, too.
    let of = match of.strip_suffix(".prototype") { Some(p) => p, None => f.map(|_| of)? };
    if f.is_some_and(|f| f.kind() == "class") || matches!(of, "window" | "global" | "globalThis" | "self") || !of.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$') { return None; }
    Some(part(name, n, f, false).owned_by(Some(of.into())))
}
/// What a name for this value is, or `other` if that is no function or class.
fn kind_of(value: Option<Node>, other: SymbolKind) -> SymbolKind { match value { Some(f) if f.kind() == "class" => Class, Some(_) => Function, None => other } }

/// `const add = function inner() {}`: it knows itself by a name of its own.
fn named_expression<'t>(at: Path<'_, 't>, n: Node<'t>, src: &str) -> Option<Def<'t>> {
    if at.parent(n).is_some_and(|p| p.kind() == "assignment_expression") { return None; }
    let (name, body) = (n.child_by_field_name("name")?, n.child_by_field_name("body")?);
    kit::text(body, src).contains(kit::text(name, src)).then(|| Def::new(Function, name, name, false))
}
/// `export default function () {}` and `export default expr`.
fn by_default<'t>(n: Node<'t>, outer: Node<'t>) -> Option<Def<'t>> {
    let name = (0..outer.child_count()).filter_map(|i| outer.child(i)).find(|c| c.kind() == "default")?;
    Some(Def::new(kind_of(Some(n), Function), name, outer, true).of(Some(n)))
}
/// `export const { read, write } = store;`
fn destructured<'t>(at: Path<'_, 't>, n: Node<'t>, src: &str) -> Option<Def<'t>> {
    let mut p = at.parent(n);
    while let Some(x) = p.filter(|x| matches!(x.kind(), "object_pattern" | "object_assignment_pattern" | "pair_pattern" | "array_pattern")) { p = at.parent(x); }
    let d = p.filter(|x| x.kind() == "variable_declarator" && at_module_level(at, *x) && !takes_module(*x, src))?;
    Some(Def::new(Constant, n, n, at.parent(d).is_some_and(|l| exported_outer(at, l).1)))
}
fn variable<'t>(at: Path<'_, 't>, n: Node<'t>, src: &str, out: &mut Vec<Def<'t>>) {
    let (Some(name), Some(declaration)) = (n.child_by_field_name("name"), at.parent(n)) else { return };
    let other = if is_const(declaration) { Constant } else { Variable };
    if name.kind() != "identifier" {
        // `const [d, { a: e }] = all;`, where `{ f }` is a node of its own.
        if !at_module_level(at, n) || takes_module(n, src) { return; }
        let exported = exported_outer(at, declaration).1;
        let mut names = vec![];
        bound(name, &mut names);
        return out.extend(names.into_iter().filter(|x| x.kind() == "identifier").map(|x| Def::new(other, x, x, exported)));
    }
    let value = n.child_by_field_name("value");
    let f = value.and_then(|v| function_in(v, src));
    if f.is_none() && !at_module_level(at, n) { return; }
    let (outer, exported) = exported_outer(at, declaration);
    if !exported && value.is_some_and(|v| is_module(v, src)) { return; }
    let single = children(declaration).filter(|c| c.kind() == "variable_declarator").count() == 1;
    out.push(Def::new(kind_of(f, other), name, if single { outer } else { n }, exported).of(f));
}
