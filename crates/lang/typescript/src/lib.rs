//! TypeScript and JavaScript: extraction and module resolution.

mod flow;

use aperture_model::*;
use aperture_module_api::tree_sitter::{Language, Node, Tree};
use aperture_module_api::*;
use aperture_syntax_kit::{self as kit, *};
use std::collections::BTreeMap;

mod packages;

pub struct TypeScript;
struct TsRules(&'static str);

fn language(path: &str) -> (Language, &'static str) {
    let ext = path.rsplit('.').next().unwrap_or("");
    match ext {
        "ts" | "mts" | "cts" => (tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(), "typescript"),
        "tsx" => (tree_sitter_typescript::LANGUAGE_TSX.into(), "typescript"),
        _ => (tree_sitter_javascript::LANGUAGE.into(), "javascript"),
    }
}
const EXTS: [&str; 8] = ["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"];

impl LanguageModule for TypeScript {
    fn id(&self) -> &'static str { "typescript" }
    fn version(&self) -> u32 { 14 }
    fn extension(&self, name: &str) -> Option<&'static str> { match name { "typescript" | "ts" => Some("ts"), "tsx" => Some("tsx"), "javascript" | "js" => Some("js"), _ => None } }
    fn matches(&self, path: &str) -> bool {
        path.rsplit_once('.').is_some_and(|(_, e)| EXTS.contains(&e))
    }
    fn config_files(&self) -> &[&'static str] { &["tsconfig.json", "tsconfig.base.json", "tsconfig.app.json", "jsconfig.json", "package.json"] }
    fn parse(&self, path: &str, src: &str) -> Option<Tree> { kit::parse(&language(path).0, src) }
    fn extract(&self, path: &str, src: &str, tree: &Tree, limits: &Limits) -> FileFacts {
        let mut f = kit::extract(&TsRules(language(path).1), path, src, tree, limits);
        // `export { a }` and `module.exports = { a }` stand apart from `a`.
        let lists: std::collections::HashSet<String> = f.imports.iter().filter(|i| i.exported && i.specifier.is_empty()).flat_map(|i| i.names.iter().map(|n| n.name.clone())).collect();
        let shown: std::collections::HashSet<String> = f.defs.iter().filter(|d| d.parent.is_none() && (d.exported || lists.contains(&d.name))).map(|d| d.name.clone()).collect();
        // What is added to an object goes wherever the object goes.
        for d in f.defs.iter_mut().filter(|d| d.parent.is_none() && match &d.owner { Some(o) => shown.contains(o), None => lists.contains(&d.name) }) { (d.exported, d.public) = (true, true); }
        f
    }
    fn packages(&self, p: &dyn ProjectView) -> Vec<Package> { TsResolver::new(p).packages(p) }
    fn resolver(&self, p: &dyn ProjectView) -> std::sync::Arc<dyn ImportResolver> { std::sync::Arc::new(TsResolver::new(p)) }
    fn tokens(&self, path: &str, src: &str) -> Vec<(Span, u64)> { self.parse(path, src).map(|t| kit::tokens(&TsRules(language(path).1), src, &t)).unwrap_or_default() }
    fn frames(&self) -> &'static [(&'static str, &'static str)] { &[("", ""), ("function* _f() {\n", "\n}"), ("async function _f() {\n", "\n}"), ("class _C {\n", "\n}"), ("(", ")"), ("switch (_x) {\n", "\n}")] }
    fn naming(&self) -> Naming { Naming { types_vanish: true, visibility: &["export", "default", "declare", "public"], ..Default::default() } }
    fn vocabulary(&self) -> &'static Vocabulary { &VOCAB }
    fn library(&self) -> &'static str { include_str!("library.txt") }
}
static VOCAB: Vocabulary = Vocabulary {
    functions: &["function_declaration", "function_expression", "arrow_function", "method_definition", "generator_function_declaration", "generator_function"],
    branches: &["if_statement", "for_statement", "for_in_statement", "while_statement", "do_statement", "switch_case", "catch_clause", "ternary_expression"],
    nesting: &["if_statement", "for_statement", "for_in_statement", "while_statement", "do_statement", "switch_statement", "catch_clause", "ternary_expression", "arrow_function", "function_expression"],
    loops: &["for_statement", "for_in_statement", "while_statement", "do_statement"],
    binary: &["binary_expression"],
    short_circuit: &["&&", "||", "??"],
    calls: &["call_expression", "new_expression"],
    allocations: &[("new_expression", ""), ("array", ""), ("object", ""), ("arrow_function", ""), ("spread_element", ""),
        ("call_expression", ".map"), ("call_expression", ".filter"), ("call_expression", ".concat"), ("call_expression", ".slice"),
        ("call_expression", "JSON.parse"), ("call_expression", "JSON.stringify"), ("call_expression", "structuredClone")],
    parameters: &["required_parameter", "optional_parameter", "rest_pattern"],
    optional: &["optional_parameter", "rest_pattern"],
    by_name: (&[], &[]),
    flow: &flow::FLOW,
    models: include_str!("models.txt"),
    implicit: &["toString", "toJSON", "valueOf", "then", "next", "return", "throw"],
    inert: &[],
};

const FN_VALUES: [&str; 4] = ["arrow_function", "function_expression", "generator_function", "class"];
/// What gives back the function that it is given, or one that runs it.
const WRAPPERS: [&str; 8] = ["forwardRef", "memo", "useCallback", "useEffectEvent", "observer", "cache", "debounce", "throttle"];
/// The function that a name stands for: one written here, or one in a wrapper,
/// as in `const Button = memo(forwardRef(function Button() {}))`.
fn function_in<'t>(v: Node<'t>, src: &str) -> Option<Node<'t>> {
    if FN_VALUES.contains(&v.kind()) { return Some(v); }
    if v.kind() != "call_expression" { return None; }
    let callee = kit::text(v.child_by_field_name("function")?, src);
    if !WRAPPERS.contains(&callee.rsplit('.').next()?) { return None; }
    function_in(v.child_by_field_name("arguments")?.named_child(0)?, src)
}
const DEF_NODES: &[&str] = &[
    "assignment_expression",
    "required_parameter", "optional_parameter", "pair", "shorthand_property_identifier", "shorthand_property_identifier_pattern", "object_assignment_pattern",
    "function_declaration", "generator_function_declaration", "function_signature", "class_declaration", "abstract_class_declaration", "interface_declaration",
    "type_alias_declaration", "enum_declaration", "internal_module", "module", "enum_assignment", "property_identifier", "method_definition", "method_signature",
    "abstract_method_signature", "public_field_definition", "field_definition", "property_signature", "variable_declarator", "function_expression", "arrow_function", "class",
    "generator_function", "ambient_declaration",
];
fn exported_outer<'t>(at: Path<'_, 't>, n: Node<'t>) -> (Node<'t>, bool) {
    match at.parent(n) {
        Some(p) if p.kind() == "export_statement" => (p, true),
        Some(p) if p.kind() == "ambient_declaration" => { let (o, e) = exported_outer(at, p); (o, e) }
        _ => (n, false),
    }
}
/// Whether an object written here is what a constant of the module holds or
/// what a function gives back, or a part of that.
fn kept<'t>(at: Path<'_, 't>, n: Node<'t>) -> bool {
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
const WHOLE: &str = "export=";
/// The name under which CommonJS code exports what it assigns to `left`:
/// `exports.a`, or `WHOLE` for `module.exports`.
fn exports<'s>(left: Node, src: &'s str) -> Option<&'s str> {
    if !matches!(left.kind(), "member_expression" | "identifier") { return None; }
    let t = kit::text(left, src);
    if matches!(t, "module.exports" | "exports") { return Some(WHOLE); }
    t.strip_prefix("module.exports.").or_else(|| t.strip_prefix("exports.")).filter(|n| n.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$'))
}
/// The same for an object's property, if that object is all of the exports.
fn in_exports<'t>(at: Path<'_, 't>, pair: Node<'t>, src: &str) -> bool {
    let up = |n: Option<Node<'t>>, kind| n.and_then(|n| at.parent(n)).filter(|p| p.kind() == kind);
    up(up(Some(pair), "object"), "assignment_expression").is_some_and(|a| a.child_by_field_name("left").and_then(|l| exports(l, src)) == Some(WHOLE) && !in_function(at, a))
}
fn in_function<'t>(at: Path<'_, 't>, n: Node<'t>) -> bool { ancestor(at, n, VOCAB.functions).is_some() }
/// `require("a")` or `require("a").b`, which stands for something of a module.
fn is_module(mut v: Node, src: &str) -> bool {
    if v.kind() == "member_expression" { let Some(o) = v.child_by_field_name("object") else { return false }; v = o; }
    v.kind() == "call_expression" && v.child_by_field_name("function").is_some_and(|f| kit::text(f, src) == "require") && v.child_by_field_name("arguments").and_then(|a| a.named_child(0)).is_some_and(|a| a.kind() == "string")
}
/// `const { a } = require("b")`: an import, whose names are defined elsewhere.
fn takes_module(declarator: Node, src: &str) -> bool {
    declarator.child_by_field_name("value").map(|v| kit::text(v, src)).is_some_and(|t| t.starts_with("require(") || t.starts_with("await import("))
}
fn at_module_level<'t>(at: Path<'_, 't>, n: Node<'t>) -> bool {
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
fn top_level(n: Node) -> bool { let mut p = n.parent(); while let Some(x) = p { if VOCAB.functions.contains(&x.kind()) { return false; } p = x.parent(); } true }
fn unquote(s: &str) -> &str { s.trim_matches(['"', '\'', '`']) }

/// The names that a pattern binds. Defaults, computed keys and types inside it
/// are uses.
fn bound<'t>(p: Node<'t>, out: &mut Vec<Node<'t>>) {
    if matches!(p.kind(), "identifier" | "shorthand_property_identifier_pattern" | "type_identifier") { out.push(p); }
    let used = |c: &Node| matches!(p.kind(), "assignment_pattern" | "object_assignment_pattern") && p.child_by_field_name("right").is_some_and(|r| r.id() == c.id()) || matches!(c.kind(), "computed_property_name" | "type_annotation");
    for c in children(p).filter(|c| !used(c)) { bound(c, out); }
}

impl Rules for TsRules {
    fn lang(&self) -> &'static str { self.0 }
    fn is_use<'t>(&self, _: Path<'_, 't>, n: Node<'t>) -> bool { n.kind() == "shorthand_property_identifier" }
    fn types(&self) -> kit::Types {
        use kit::Pat::*;
        kit::Types {
            dialect: kit::Dialect::TypeScript,
            holds: &[("variable_declarator", "name", "type", "value"), ("assignment_expression", "left", "", "right"), ("required_parameter", "pattern", "type", "value"), ("optional_parameter", "pattern", "type", "value"),
                ("public_field_definition", "name", "type", "value"), ("field_definition", "property", "", "value"), ("property_signature", "name", "type", ""), ("pair", "key", "", "value")],
            each: &[("for_in_statement", "left", "right")],
            patterns: &[("object_pattern", Parts("key", "value")), ("array_pattern", Row), ("assignment_pattern", Same("left")), ("object_assignment_pattern", Same("left"))],
            makes: &[("new_expression", "constructor"), ("as_expression", ""), ("type_assertion", "0")], members: &[("member_expression", "object", "property")], calls: &[("call_expression", "function", "arguments")],
            elements: &[("subscript_expression", "object")], lists: &["array"], objects: &["object"], settles: &["await_expression"], yields: &["yield_expression"],
            choices: &[("ternary_expression", "consequence"), ("binary_expression", "")], aliases: &[("type_alias_declaration", "value")],
            turns: &[("Object.values", "values"), ("Object.entries", "entries"), ("Array.from", ""), ("structuredClone", ""), ("Object.freeze", ""), ("Promise.all", "all"), ("Promise.race", "race"), ("Promise.any", "race")],
            functions: &["function_declaration", "function_expression", "arrow_function", "method_definition", "generator_function_declaration", "generator_function", "method_signature", "function_signature", "abstract_method_signature"], result: "return_type", returns: "return_statement", literals: &FN_VALUES, generics: &["type_parameters"],
            same: &["parenthesized_expression", "non_null_expression"], first: &["satisfies_expression"], untold: &["any", "unknown", "object", "Object", "Function"], fields: &["accessibility_modifier", "readonly"], this: &["this"], modules: &["require"], promises: "import", ..Default::default()
        }
    }
    fn defs<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str, parent: Option<SymbolKind>, out: &mut Vec<Def<'t>>) {
        let field = |f: &str| n.child_by_field_name(f);
        let mut push = |kind, name: Node<'t>, outer: Node<'t>, params, body, exported| {
            out.push(Def { kind, name, name_text: None, owner: None, outer, params, body, exported })
        };
        // Finding a parent walks down from the root, so skip the many nodes that cannot match.
        if !DEF_NODES.contains(&n.kind()) { return; }
        let (outer, exp) = exported_outer(at, n);
        let default = outer.kind() == "export_statement";
        match n.kind() {
            "function_declaration" | "generator_function_declaration" | "function_signature" => {
                if let Some(name) = field("name") { push(SymbolKind::Function, name, outer, field("parameters"), field("body"), exp) }
            }
            "class_declaration" | "abstract_class_declaration" => {
                if let Some(name) = field("name") { push(SymbolKind::Class, name, outer, None, field("body"), exp) }
            }
            "interface_declaration" => if let Some(name) = field("name") { push(SymbolKind::Interface, name, outer, None, field("body"), exp) },
            "type_alias_declaration" => if let Some(name) = field("name") { push(SymbolKind::TypeAlias, name, outer, None, None, exp) },
            "enum_declaration" => if let Some(name) = field("name") { push(SymbolKind::Enum, name, outer, None, field("body"), exp) },
            "internal_module" | "module" => if let Some(name) = field("name") {
                let outer = match at.parent(outer) { Some(p) if p.kind() == "expression_statement" => { let (o, _) = exported_outer(at, p); o } _ => outer };
                let e = exp || outer.kind() == "export_statement";
                push(SymbolKind::Module, name, outer, None, field("body"), e)
            },
            "enum_assignment" => if let Some(name) = field("name") { push(SymbolKind::EnumMember, name, n, None, None, true) },
            "property_identifier" if at.parent(n).is_some_and(|p| p.kind() == "enum_body") => push(SymbolKind::EnumMember, n, n, None, None, true),
            "method_definition" | "method_signature" | "abstract_method_signature" => if let Some(name) = field("name") {
                let t = kit::text(name, src);
                // A method of an object goes wherever the object goes.
                let private = at.parent(n).is_some_and(|p| p.kind() == "object") && !in_exports(at, n, src) || t.starts_with('#') || children(n).any(|c| c.kind() == "accessibility_modifier" && kit::text(c, src) != "public");
                push(if t == "constructor" { SymbolKind::Constructor } else { SymbolKind::Method }, name, n, field("parameters"), field("body"), !private)
            },
            "public_field_definition" | "field_definition" | "property_signature" => {
                let Some(name) = field("name").or_else(|| field("property")) else { return };
                if parent.is_none() { return; }
                let v = field("value");
                let f = v.and_then(|v| function_in(v, src));
                let private = children(n).any(|c| c.kind() == "accessibility_modifier" && kit::text(c, src) != "public");
                push(if f.is_some() { SymbolKind::Method } else { SymbolKind::Property }, name, n,
                    f.and_then(|f| f.child_by_field_name("parameters")), f.and_then(|f| f.child_by_field_name("body")), !private)
            }
            // `constructor(private db: Db)` makes a field of the class.
            "required_parameter" | "optional_parameter" if children(n).any(|c| matches!(c.kind(), "accessibility_modifier" | "override_modifier") || c.kind() == "readonly") || n.child(0).is_some_and(|c| c.kind() == "readonly") => {
                let Some(name) = field("pattern").filter(|x| x.kind() == "identifier") else { return };
                let class = ancestor(at, n, &["class_declaration", "abstract_class_declaration", "class"]).and_then(|c| c.child_by_field_name("name")).map(|c| kit::text(c, src).to_string());
                let private = children(n).any(|c| c.kind() == "accessibility_modifier" && kit::text(c, src) != "public");
                out.push(Def { kind: SymbolKind::Property, name, name_text: None, owner: class, outer: n, params: None, body: None, exported: !private });
            }
            // The parts of an object that a constant holds or a function
            // gives back are asked for by name elsewhere.
            "pair" => {
                let Some(name) = field("key").filter(|k| k.kind() == "property_identifier") else { return };
                let f = field("value").and_then(|v| function_in(v, src));
                if let Some(f) = f && parent.is_none() && in_exports(at, n, src) { return push(SymbolKind::Function, name, n, f.child_by_field_name("parameters"), f.child_by_field_name("body"), true); }
                if parent.is_none() || !kept(at, n) { return; }
                push(if f.is_some() { SymbolKind::Method } else { SymbolKind::Property }, name, n, f.and_then(|f| f.child_by_field_name("parameters")), f.and_then(|f| f.child_by_field_name("body")), false)
            }
            // `exports.a = function () {}` and `module.exports = class A {}`.
            "assignment_expression" => {
                let (Some(left), Some(right)) = (field("left"), field("right")) else { return };
                if in_function(at, n) { return; }
                let Some(as_) = exports(left, src) else {
                    // `app.use = function () {}`, `Cart.prototype.add = function () {}`.
                    let (f, Some(name), Some(of)) = (function_in(right, src), left.child_by_field_name("property").filter(|p| p.kind() == "property_identifier"), left.child_by_field_name("object")) else { return };
                    let of = kit::text(of, src);
                    // `Cart.prototype.add = add` gives it a part, too.
                    let (of, f) = match (of.strip_suffix(".prototype"), f) { (Some(p), f) => (p, f), (None, Some(f)) => (of, Some(f)), _ => return };
                    if f.is_some_and(|f| f.kind() == "class") || matches!(of, "window" | "global" | "globalThis" | "self") || !of.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$') { return; }
                    out.push(Def { kind: if f.is_some() { SymbolKind::Method } else { SymbolKind::Property }, name, name_text: None, owner: Some(of.into()), outer: n, params: f.and_then(|f| f.child_by_field_name("parameters")), body: f.and_then(|f| f.child_by_field_name("body")), exported: false });
                    return;
                };
                let f = function_in(right, src);
                // What only passes on something that has its own place is no definition.
                if f.is_none() && (as_ == WHOLE || is_module(right, src) || matches!(right.kind(), "identifier" | "member_expression" | "assignment_expression")) { return; }
                let own = f.and_then(|f| f.child_by_field_name("name")).filter(|_| as_ == WHOLE);
                let Some(name) = own.or_else(|| left.child_by_field_name("property")) else { return };
                push(match f { Some(f) if f.kind() == "class" => SymbolKind::Class, Some(_) => SymbolKind::Function, None => SymbolKind::Constant }, name, n, f.and_then(|f| f.child_by_field_name("parameters")), f.and_then(|f| f.child_by_field_name("body")), true)
            }
            "shorthand_property_identifier" if parent.is_some() && kept(at, n) => push(SymbolKind::Property, n, n, None, None, false),
            // `const add = function inner() {}`: it knows itself by a name of its own.
            "function_expression" if !default && at.parent(n).is_none_or(|p| p.kind() != "assignment_expression") => if let Some(name) = field("name").filter(|x| field("body").is_some_and(|b| kit::text(b, src).contains(kit::text(*x, src)))) { push(SymbolKind::Function, name, name, None, None, false) },
            // `export const { read, write } = store;`
            "shorthand_property_identifier_pattern" => {
                let mut p = at.parent(n);
                while let Some(x) = p.filter(|x| matches!(x.kind(), "object_pattern" | "object_assignment_pattern" | "pair_pattern" | "array_pattern")) { p = at.parent(x); }
                let Some(d) = p.filter(|x| x.kind() == "variable_declarator" && at_module_level(at, *x) && !takes_module(*x, src)) else { return };
                push(SymbolKind::Constant, n, n, None, None, at.parent(d).is_some_and(|l| exported_outer(at, l).1))
            }
            "variable_declarator" => {
                let Some(name) = field("name") else { return };
                if name.kind() != "identifier" {
                    // `const [d, { a: e }] = all;`, where `{ f }` is a node of its own.
                    if !at_module_level(at, n) || takes_module(n, src) { return; }
                    let of = at.parent(n);
                    let exported = of.is_some_and(|l| exported_outer(at, l).1);
                    let kind = if of.and_then(|d| d.child(0)).is_some_and(|c| c.kind() == "const") { SymbolKind::Constant } else { SymbolKind::Variable };
                    let mut v = vec![];
                    bound(name, &mut v);
                    for x in v.into_iter().filter(|x| x.kind() == "identifier") { push(kind, x, x, None, None, exported); }
                    return;
                }
                let Some(decl) = at.parent(n) else { return };
                let f = field("value").and_then(|v| function_in(v, src));
                if f.is_none() && !at_module_level(at, n) { return; }
                let is_const = decl.child(0).is_some_and(|c| c.kind() == "const");
                let kind = match f { Some(f) if f.kind() == "class" => SymbolKind::Class, Some(_) => SymbolKind::Function, None if is_const => SymbolKind::Constant, None => SymbolKind::Variable };
                let (o, e) = exported_outer(at, decl);
                if !e && field("value").is_some_and(|v| is_module(v, src)) { return; }
                let single = children(decl).filter(|c| c.kind() == "variable_declarator").count() == 1;
                push(kind, name, if single { o } else { n }, f.and_then(|f| f.child_by_field_name("parameters")), f.and_then(|f| f.child_by_field_name("body")), e)
            }
            // `export default function () {}` and `export default expr`.
            "function_expression" | "arrow_function" | "class" if default && n.child_by_field_name("name").is_none() => {
                if let Some(kw) = (0..outer.child_count()).filter_map(|i| outer.child(i)).find(|c| c.kind() == "default") {
                    push(if n.kind() == "class" { SymbolKind::Class } else { SymbolKind::Function }, kw, outer, field("parameters"), field("body"), true)
                }
            }
            _ => {}
        }
    }
    fn public(&self, d: &Def, _: Option<&DefFact>, _: &str) -> bool { d.exported && d.name.kind() != "private_property_identifier" }
    fn imports(&self, n: Node, src: &str, out: &mut Vec<ImportFact>) {
        let t = |n: Node| kit::text(n, src).to_string();
        let source = n.child_by_field_name("source").map(|s| unquote(kit::text(s, src)).to_string());
        let type_kw = |n: Node| (0..n.child_count()).filter_map(|i| n.child(i)).any(|c| c.kind() == "type");
        let mk = |specifier: String, mechanism, names, exported| ImportFact { specifier, mechanism, names, span: span(n), in_def: None, exported, public: exported, hidden: false };
        match n.kind() {
            "import_statement" => {
                let mut names = Vec::new();
                let mut all_types = true;
                for clause in children(n) {
                    if clause.kind() == "import_require_clause" {
                        let id = children(clause).find(|c| c.kind() == "identifier").map(t).unwrap_or_default();
                        if let Some(s) = clause.child_by_field_name("source") {
                            out.push(mk(unquote(kit::text(s, src)).into(), ImportMechanism::Require, vec![ImportedName { name: "*".into(), alias: id }], false));
                        }
                        return;
                    }
                    for c in children(clause).filter(|_| clause.kind() == "import_clause") {
                        match c.kind() {
                            "identifier" => { all_types = false; names.push(ImportedName { name: "default".into(), alias: t(c) }) }
                            "namespace_import" => { all_types = false; names.push(ImportedName { name: "*".into(), alias: children(c).next().map(t).unwrap_or_default() }) }
                            "named_imports" => for s in children(c).filter(|s| s.kind() == "import_specifier") {
                                all_types &= type_kw(s);
                                let name = s.child_by_field_name("name").map(|x| unquote(&t(x)).to_string()).unwrap_or_default();
                                names.push(ImportedName { alias: s.child_by_field_name("alias").map(t).unwrap_or_else(|| name.clone()), name });
                            },
                            _ => {}
                        }
                    }
                }
                let types = type_kw(n) || (all_types && !names.is_empty());
                if let Some(s) = source { out.push(mk(s, if types { ImportMechanism::TypeOnly } else { ImportMechanism::Static }, names, false)) }
            }
            "export_statement" => {
                let clause = children(n).find(|c| c.kind() == "export_clause");
                let mut names = Vec::new();
                for s in clause.into_iter().flat_map(children).filter(|s| s.kind() == "export_specifier") {
                    let name = s.child_by_field_name("name").map(t).unwrap_or_default();
                    names.push(ImportedName { alias: s.child_by_field_name("alias").map(t).unwrap_or_else(|| name.clone()), name });
                }
                match source {
                    Some(s) => {
                        if let Some(ns) = children(n).find(|c| c.kind() == "namespace_export") {
                            names.push(ImportedName { name: "*".into(), alias: children(ns).next().map(t).unwrap_or_default() });
                        } else if clause.is_none() {
                            names.push(ImportedName { name: "*".into(), alias: String::new() });
                        }
                        out.push(mk(s, ImportMechanism::ReExport, names, true));
                    }
                    // `export { a, b as c }`: a re-export of this file's own names.
                    None if clause.is_some() => out.push(mk(String::new(), ImportMechanism::ReExport, names, true)),
                    // `export = foo;`
                    None if n.child(1).is_some_and(|c| c.kind() == "=") => if let Some(v) = n.named_child(0).filter(|v| v.kind() == "identifier") {
                        out.push(mk(String::new(), ImportMechanism::ReExport, vec![ImportedName { name: t(v), alias: WHOLE.into() }], true));
                    },
                    // `export default foo;`
                    None => if let Some(v) = n.child_by_field_name("value").filter(|v| v.kind() == "identifier") {
                        out.push(mk(String::new(), ImportMechanism::ReExport, vec![ImportedName { name: t(v), alias: "default".into() }], true));
                    },
                }
            }
            // CommonJS: a list of this file's own names, as in `export { a }`.
            "assignment_expression" => {
                let (Some(left), Some(mut right)) = (n.child_by_field_name("left"), n.child_by_field_name("right")) else { return };
                let Some(as_) = exports(left, src).filter(|_| top_level(n)) else { return };
                while right.kind() == "assignment_expression" { let Some(r) = right.child_by_field_name("right") else { return }; right = r; }
                // Each covers only the name, so that the code around stays visible.
                let mut pass = |name: String, alias: &str, at: Node| out.push(ImportFact { specifier: String::new(), mechanism: ImportMechanism::ReExport, names: vec![ImportedName { name, alias: alias.into() }], span: span(at), in_def: None, exported: true, public: true, hidden: false });
                // `const app = module.exports = {}`.
                let mut up = n.parent();
                while let Some(x) = up.filter(|x| x.kind() == "assignment_expression") { up = x.parent(); }
                if as_ == WHOLE && let Some(b) = up.filter(|d| d.kind() == "variable_declarator").and_then(|d| d.child_by_field_name("name")).filter(|b| b.kind() == "identifier") { return pass(t(b), as_, left); }
                match right.kind() {
                    "identifier" => pass(t(right), as_, right),
                    "object" if as_ == WHOLE => for c in children(right) { match c.kind() {
                        "shorthand_property_identifier" => pass(t(c), &t(c), c),
                        "pair" => if let (Some(k), Some(v)) = (c.child_by_field_name("key"), c.child_by_field_name("value").filter(|v| v.kind() == "identifier")) { pass(t(v), unquote(&t(k)), v) },
                        _ => {}
                    } },
                    _ => if let Some(f) = function_in(right, src).filter(|_| as_ == WHOLE) { pass(f.child_by_field_name("name").map_or_else(|| "exports".into(), t), as_, left) },
                }
            }
            "call_expression" => {
                let Some(f) = n.child_by_field_name("function") else { return };
                let mech = match kit::text(f, src) { "import" => ImportMechanism::Dynamic, "require" => ImportMechanism::Require, _ => return };
                let Some(arg) = n.child_by_field_name("arguments").and_then(|a| a.named_child(0)).filter(|a| a.kind() == "string") else { return };
                let mut names = Vec::new();
                let mut up = n.parent();
                while let Some(x) = up.filter(|x| matches!(x.kind(), "await_expression" | "parenthesized_expression" | "as_expression")) { up = x.parent(); }
                // `require("a").b`, and `import("./a").B` as a type: one thing of it.
                let of = up.filter(|x| x.kind() == "member_expression").and_then(|x| x.child_by_field_name("property")).filter(|p| mech == ImportMechanism::Require || n.parent() == up && !matches!(kit::text(*p, src), "then" | "catch" | "finally"));
                let part = of.map(t);
                if part.is_some() { up = up.and_then(|x| x.parent()); }
                let part = part.unwrap_or_else(|| "*".into());
                // `module.exports = require("a")`, or in it `{ a: require("a"), ...require("b") }`.
                let whole = |o: Option<Node>| o.filter(|o| o.kind() == "object").and_then(|o| o.parent()).filter(|a| a.kind() == "assignment_expression" && a.child_by_field_name("left").and_then(|l| exports(l, src)) == Some(WHOLE) && top_level(*a)).is_some();
                let passed: Vec<&str> = match up { Some(x) => match x.kind() {
                    "assignment_expression" if top_level(x) => match x.child_by_field_name("left").and_then(|l| exports(l, src)) { Some(WHOLE) if part == "*" => vec![WHOLE, ""], Some(n) => vec![n], None => vec![] },
                    "pair" if whole(x.parent()) => x.child_by_field_name("key").map(|k| unquote(kit::text(k, src))).into_iter().collect(),
                    "spread_element" if whole(x.parent()) => vec![""],
                    _ => vec![],
                } None => vec![] };
                if !passed.is_empty() {
                    let names = passed.into_iter().map(|a| ImportedName { name: part.clone(), alias: a.into() }).collect();
                    out.push(ImportFact { specifier: unquote(kit::text(arg, src)).into(), mechanism: ImportMechanism::ReExport, names, span: span(arg), in_def: None, exported: true, public: true, hidden: false });
                    return;
                }
                // Before it is waited for it is a promise, whatever its name.
                let kept = up.filter(|p| mech == ImportMechanism::Dynamic && n.parent() == up && p.child_by_field_name("name").is_some_and(|b| b.kind() == "identifier"));
                if let Some(d) = up.filter(|p| p.kind() == "variable_declarator" && kept.is_none()) && let Some(b) = d.child_by_field_name("name") {
                    if b.kind() == "identifier" { names.push(ImportedName { name: part.clone(), alias: t(b) }) }
                    for c in children(b).filter(|_| b.kind() == "object_pattern" && part == "*") {
                        match c.kind() {
                            "shorthand_property_identifier_pattern" => names.push(ImportedName { name: t(c), alias: t(c) }),
                            "pair_pattern" => if let (Some(k), Some(v)) = (c.child_by_field_name("key"), c.child_by_field_name("value")) {
                                names.push(ImportedName { name: t(k), alias: t(v) })
                            },
                            _ => {}
                        }
                    }
                }
                if names.is_empty() && mech == ImportMechanism::Dynamic && part == "*" && up.is_some_and(|x| x.kind() == "member_expression" || kept.is_some()) { names.push(ImportedName { name: part.clone(), alias: kit::types::brought(n.start_byte()) }); }
                // `run(require("a").b)`: used without a name of its own.
                if names.is_empty() && part != "*" { names.push(ImportedName { name: part.clone(), alias: String::new() }); }
                // Cover only the specifier and that, so other identifiers stay visible.
                out.push(ImportFact { specifier: unquote(kit::text(arg, src)).into(), mechanism: mech, names, span: Span::new(arg.start_byte(), of.unwrap_or(arg).end_byte()), in_def: None, exported: false, public: false, hidden: false });
            }
            _ => {}
        }
    }
    fn locals<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str, out: &mut Vec<Local>) {
        let (pattern, scope) = match n.kind() {
            "required_parameter" | "optional_parameter" => (n.child_by_field_name("pattern"), ancestor(at, n, VOCAB.functions)),
            "identifier" | "object_pattern" | "array_pattern" | "rest_pattern" | "assignment_pattern"
                if at.parent(n).is_some_and(|p| p.kind() == "formal_parameters") => (Some(n), ancestor(at, n, VOCAB.functions)),
            "arrow_function" => (n.child_by_field_name("parameter"), Some(n)),
            "catch_clause" => (n.child_by_field_name("parameter"), Some(n)),
            "for_in_statement" => (n.child_by_field_name("left"), Some(n)),
            "variable_declarator" if !at_module_level(at, n) => {
                // A function kept in a constant is a definition, which calls
                // of it lead to, not a value of unknown origin.
                if takes_module(n, src) || n.child_by_field_name("value").is_some_and(|v| function_in(v, src).is_some()) { return; }
                // `var` holds in the whole function, whatever block it is in.
                let of = at.parent(n).filter(|p| p.kind() == "variable_declaration").and_then(|_| ancestor(at, n, VOCAB.functions));
                (n.child_by_field_name("name"), of.or_else(|| ancestor(at, n, &["statement_block", "for_statement", "program"])))
            }
            "type_parameter" => (n.child_by_field_name("name"), at.parent(n).and_then(|p| at.parent(p))),
            _ => return,
        };
        let (Some(p), Some(s)) = (pattern, scope) else { return };
        let mut v = Vec::new();
        bound(p, &mut v);
        out.extend(v.into_iter().map(|x| Local { name: kit::text(x, src).into(), scope: span(s) }));
    }
    fn reference<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str) -> Option<Ref> {
        let p = at.parent(n)?;
        let kind = n.kind();
        let is = |f: &str| p.child_by_field_name(f).is_some_and(|x| x.id() == n.id());
        let callee = |x: Node| at.parent(x).is_some_and(|g| matches!(g.kind(), "call_expression" | "new_expression")
            && (g.child_by_field_name("function").or_else(|| g.child_by_field_name("constructor"))).is_some_and(|f| f.id() == x.id()));
        let heritage = |x: Node| {
            let mut a = at.parent(x);
            while let Some(y) = a {
                match y.kind() {
                    "extends_clause" | "extends_type_clause" => return Some(RefKind::Extends),
                    "class_heritage" => return Some(RefKind::Extends),
                    "implements_clause" => return Some(RefKind::Implements),
                    "generic_type" | "member_expression" | "nested_type_identifier" => a = at.parent(y),
                    _ => return None,
                }
            }
            None
        };
        match kind {
            "statement_identifier" | "shorthand_property_identifier_pattern" => None,
            "property_identifier" | "private_property_identifier" => {
                if p.kind() != "member_expression" { return None; }
                let q = p.child_by_field_name("object").map(|o| {
                    let t = kit::text(o, src);
                    // A receiver that is not a plain path has an unknown type.
                    if t.len() <= 80 && t.chars().all(|c| c.is_alphanumeric() || "_$.".contains(c)) { t.to_string() } else { "?".into() }
                });
                let write = at.parent(p).is_some_and(|g| matches!(g.kind(), "assignment_expression" | "augmented_assignment_expression") && g.child_by_field_name("left").is_some_and(|l| l.id() == p.id()));
                Some(Ref { kind: heritage(p).unwrap_or(if callee(p) { RefKind::Call } else if write { RefKind::Write } else { RefKind::Read }), qualifier: q })
            }
            "type_identifier" => {
                if p.kind() == "type_parameter" { return None; }
                let q = (p.kind() == "nested_type_identifier").then(|| p.child_by_field_name("module").map(|m| kit::text(m, src).to_string())).flatten();
                Some(Ref { kind: heritage(n).unwrap_or(RefKind::Type), qualifier: q })
            }
            _ => {
                if matches!(p.kind(), "labeled_statement" | "pair_pattern" | "predefined_type" | "export_specifier" | "required_parameter" | "optional_parameter") && !is("value") { return None; }
                if p.kind() == "variable_declarator" && is("name") { return None; }
                let jsx = matches!(p.kind(), "jsx_opening_element" | "jsx_self_closing_element");
                if p.kind() == "jsx_closing_element" { return None; }
                // `<div>`: what the project says of such elements, if it does.
                if jsx && kit::text(n, src).starts_with(|c: char| c.is_lowercase()) { return Some(Ref { kind: RefKind::Read, qualifier: Some(":JSX/IntrinsicElements".into()) }); }
                let write = matches!(p.kind(), "assignment_expression" | "augmented_assignment_expression") && is("left");
                let k = heritage(n).unwrap_or(if callee(n) || jsx { RefKind::Call } else if write { RefKind::Write }
                    else if matches!(p.kind(), "nested_type_identifier" | "type_query") { RefKind::Type } else { RefKind::Read });
                Some(Ref { kind: k, qualifier: None })
            }
        }
    }
    fn is_attribute(&self, k: &str) -> bool { k == "decorator" }
}

struct TsResolver {
    configs: BTreeMap<String, TsConfig>,
    /// Folders by the name of the package in them. More than one can have it,
    /// for example a fixture or a copy.
    packages: BTreeMap<String, Vec<String>>,
    /// `package.json` by its folder.
    manifests: BTreeMap<String, serde_json::Value>,
    /// Roots of workspaces and the folders they say are members.
    workspaces: BTreeMap<String, Vec<String>>,
}
/// Does a path fit a member pattern such as `packages/*` or `apps/**`?
fn member(pattern: &[&str], path: &[&str]) -> bool {
    match (pattern.split_first(), path.split_first()) {
        (None, None) => true,
        (Some((&"**", rest)), _) => member(rest, path) || path.split_first().is_some_and(|(_, p)| member(pattern, p)),
        (Some((a, rest)), Some((b, path))) => a.split_once('*').map_or(a == b, |(x, y)| b.len() >= x.len() + y.len() && b.starts_with(x) && b.ends_with(y)) && member(rest, path),
        _ => false,
    }
}
fn parts(p: &str) -> Vec<&str> { p.split('/').filter(|s| !s.is_empty() && *s != ".").collect() }
/// The list under `packages:` in `pnpm-workspace.yaml`.
fn pnpm(s: &str) -> Vec<String> {
    s.lines().skip_while(|l| l.trim_end() != "packages:").skip(1).take_while(|l| l.trim().is_empty() || l.trim_start().starts_with(['-', '#']))
        .filter_map(|l| Some(l.trim().strip_prefix('-')?.split(" #").next()?.trim().trim_matches(['"', '\'']).to_string())).collect()
}
/// What an `exports` or `imports` entry leads to; the source before what is
/// built from it.
fn leads(v: &serde_json::Value) -> Vec<&str> {
    match v {
        serde_json::Value::String(s) => vec![s],
        serde_json::Value::Array(a) => a.iter().flat_map(leads).collect(),
        serde_json::Value::Object(o) => {
            const FIRST: [&str; 6] = ["source", "types", "import", "module", "default", "require"];
            FIRST.iter().filter_map(|k| o.get(*k)).chain(o.iter().filter(|(k, _)| !FIRST.contains(&k.as_str())).map(|(_, v)| v)).flat_map(leads).collect()
        }
        _ => vec![],
    }
}
/// The entry of such a map for `key`, with what its `*` stands for.
fn entry<'v, 'k>(map: &'v serde_json::Value, key: &'k str) -> Option<(&'v serde_json::Value, &'k str)> {
    let o = map.as_object()?;
    if let Some(v) = o.get(key) { return Some((v, "")); }
    o.iter().filter_map(|(k, v)| { let (a, b) = k.split_once('*')?; Some((a.len(), v, key.strip_prefix(a)?.strip_suffix(b)?)) }).max_by_key(|x| x.0).map(|x| (x.1, x.2))
}
#[derive(Default, Clone)]
struct TsConfig { base: Option<String>, paths: Vec<(String, Vec<String>)>, paths_dir: String }

/// tsconfig allows comments and trailing commas.
fn jsonc(s: &str) -> Option<serde_json::Value> {
    let mut out = String::with_capacity(s.len());
    let mut it = s.trim_start_matches('\u{feff}').chars().peekable();
    let mut in_str = false;
    while let Some(c) = it.next() {
        if in_str {
            out.push(c);
            if c == '\\' { out.extend(it.next()); } else if c == '"' { in_str = false }
        } else if c == '/' && it.peek() == Some(&'/') {
            for d in it.by_ref() { if d == '\n' { break } }
        } else if c == '/' && it.peek() == Some(&'*') {
            it.next();
            let mut last = ' ';
            for d in it.by_ref() { if last == '*' && d == '/' { break } last = d; }
        } else {
            if c == '"' { in_str = true }
            if matches!(c, '}' | ']') {
                let t = out.trim_end();
                if t.ends_with(',') { out.truncate(t.len() - 1); }
            }
            out.push(c);
        }
    }
    serde_json::from_str(&out).ok()
}
impl TsResolver {
    fn new(p: &dyn ProjectView) -> Self {
        let mut r = TsResolver { configs: BTreeMap::new(), packages: BTreeMap::new(), manifests: BTreeMap::new(), workspaces: BTreeMap::new() };
        for path in p.paths().iter().filter(|x| x.as_str() == "package.json" || x.ends_with("/package.json")) {
            let Some(v) = p.read(path).and_then(|s| jsonc(&s)) else { continue };
            let dir = dir_of(path);
            if let Some(n) = v["name"].as_str() { r.packages.entry(n.into()).or_default().push(dir.into()); }
            let w = v["workspaces"].as_array().or_else(|| v["workspaces"]["packages"].as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>())
                .or_else(|| p.read(&join(dir, "pnpm-workspace.yaml")?).map(|s| pnpm(&s)));
            if let Some(w) = w { r.workspaces.insert(dir.into(), w); }
            r.manifests.insert(dir_of(path).into(), v);
        }
        for path in p.paths() {
            let name = path.rsplit('/').next().unwrap_or("");
            if name == "tsconfig.json" || name == "jsconfig.json" {
                let c = r.config(p, path, 0);
                r.configs.insert(dir_of(path).into(), c);
            }
        }
        r
    }
    /// The packages of this name, the one that `from` means first: itself, a
    /// member of the same workspace, then whichever is nearest.
    fn called(&self, from: &str, name: &str) -> Vec<&String> {
        let mut all: Vec<&String> = self.packages.get(name).into_iter().flatten().collect();
        if all.len() < 2 { return all; }
        let holds = |d: &str| d.is_empty() || from.strip_prefix(d).is_some_and(|r| r.starts_with('/'));
        let root = self.workspaces.iter().filter(|(d, _)| holds(d)).max_by_key(|(d, _)| d.len());
        let member = |d: &str| root.is_some_and(|(r, all)| {
            let Some(inner) = (if r.is_empty() { Some(d) } else { d.strip_prefix(r.as_str()).and_then(|x| x.strip_prefix('/')) }) else { return false };
            let fits = |x: &str| member(&parts(x), &parts(inner));
            all.iter().any(|x| !x.starts_with('!') && fits(x)) && !all.iter().filter_map(|x| x.strip_prefix('!')).any(fits)
        });
        let near = |d: &str| parts(d).iter().zip(parts(from)).take_while(|(a, b)| **a == *b).count();
        let own = all.iter().filter(|d| holds(d)).map(|d| d.len()).max();
        all.sort_by_key(|d| (!(holds(d) && Some(d.len()) == own), !member(d), std::cmp::Reverse(near(d)), parts(d).len(), d.as_str()));
        all
    }
    fn config(&self, p: &dyn ProjectView, path: &str, depth: u8) -> TsConfig {
        let Some(v) = p.read(path).and_then(|s| jsonc(&s)) else { return TsConfig::default() };
        let dir = dir_of(path);
        let mut c = TsConfig::default();
        let ext: Vec<&str> = match &v["extends"] {
            serde_json::Value::String(s) => vec![s], serde_json::Value::Array(a) => a.iter().filter_map(|x| x.as_str()).collect(), _ => vec![],
        };
        for e in ext.into_iter().filter(|_| depth < 8) {
            // `@repo/tsconfig/base.json` is a file of another package.
            let whole = if e.starts_with('.') { join(dir, e) } else { self.packages.keys().find_map(|n| join(self.called(path, n).first()?, e.strip_prefix(n.as_str()).filter(|r| r.is_empty() || r.starts_with('/'))?.strip_prefix('/').unwrap_or("tsconfig.json"))) };
            if let Some(j) = whole {
                let f = if p.exists(&j) { j } else { format!("{j}.json") };
                if p.exists(&f) { c = self.config(p, &f, depth + 1); }
            }
        }
        let o = &v["compilerOptions"];
        if let Some(b) = o["baseUrl"].as_str() { c.base = join(dir, b); }
        if let Some(m) = o["paths"].as_object() {
            c.paths = m.iter().map(|(k, v)| (k.clone(), v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect())).collect();
            // Longest prefix first, as the compiler does.
            c.paths.sort_by_key(|(k, _)| std::cmp::Reverse(k.split('*').next().unwrap_or("").len()));
            c.paths_dir = c.base.clone().unwrap_or_else(|| dir.into());
        }
        // A config may only name others, as new Vite projects do.
        if c.paths.is_empty() && c.base.is_none() && depth < 8 {
            for r in v["references"].as_array().into_iter().flatten().filter_map(|r| r["path"].as_str()).filter(|r| r.ends_with(".json")) {
                let Some(f) = join(dir, r).filter(|f| dir_of(f) == dir && p.exists(f)) else { continue };
                let there = self.config(p, &f, depth + 1);
                if !there.paths.is_empty() || there.base.is_some() { return there; }
            }
        }
        c
    }
    fn file(p: &dyn ProjectView, base: &str) -> Option<String> {
        if base.rsplit('/').next().is_some_and(|b| b.contains('.')) && p.exists(base) { return Some(base.into()); }
        // `./x.js` in source may mean `./x.ts`.
        if let Some((stem, e)) = base.rsplit_once('.') {
            let alt: &[&str] = match e { "js" => &["ts", "tsx"], "jsx" => &["tsx"], "mjs" => &["mts"], "cjs" => &["cts"], _ => &[] };
            if let Some(f) = alt.iter().map(|a| format!("{stem}.{a}")).find(|f| p.exists(f)) { return Some(f); }
        }
        let tries = ["ts", "tsx", "d.ts", "mts", "cts", "js", "jsx", "mjs", "cjs", "json"];
        let pre = if base.is_empty() { String::new() } else { format!("{base}/") };
        tries.iter().filter(|_| !base.is_empty()).map(|e| format!("{base}.{e}")).chain(tries.iter().map(|e| format!("{pre}index.{e}"))).find(|f| p.exists(f))
    }
    fn package(&self, p: &dyn ProjectView, dir: &str, sub: &str) -> Option<String> {
        let source = |e: &str| packages::source(p, dir, e);
        let v = self.manifests.get(dir)?;
        if !sub.is_empty() {
            if let Some((to, star)) = entry(&v["exports"], &format!("./{sub}")) && let Some(f) = leads(to).into_iter().find_map(|t| source(&t.replace('*', star))) { return Some(f); }
            return [join(dir, sub), join(dir, &format!("src/{sub}"))].into_iter().flatten().find_map(|b| Self::file(p, &b));
        }
        let x = &v["exports"];
        let main = if x.get(".").is_some() { &x["."] } else if x.as_object().is_some_and(|o| o.keys().any(|k| k.starts_with('.'))) { &serde_json::Value::Null } else { x };
        for e in [&v["source"], main, &v["types"], &v["module"], &v["main"]].into_iter().flat_map(leads) { if let Some(f) = source(e) { return Some(f); } }
        ["src/index", "index"].iter().find_map(|s| Self::file(p, &join(dir, s)?))
    }
}
impl ImportResolver for TsResolver {
    fn for_all(&self, path: &str) -> bool { path.ends_with(".d.ts") }
    fn resolve(&self, from: &str, i: &ImportFact, p: &dyn ProjectView) -> Vec<ImportTarget> {
        let s = i.specifier.as_str();
        if s.is_empty() { return vec![]; }
        let file = |f: Option<String>| f.map(ImportTarget::File).into_iter().collect::<Vec<_>>();
        if s.starts_with('.') { return file(join(dir_of(from), s).and_then(|b| Self::file(p, &b))); }
        let mut d = dir_of(from);
        let cfg = loop {
            if let Some(c) = self.configs.get(d) { break Some(c); }
            if d.is_empty() { break None; }
            d = dir_of(d);
        };
        if let Some(c) = cfg {
            for (pat, to) in &c.paths {
                let hit = match pat.split_once('*') {
                    Some((a, b)) => s.strip_prefix(a).and_then(|r| r.strip_suffix(b)),
                    None => (pat == s).then_some(""),
                };
                if let Some(star) = hit && let Some(f) = to.iter().find_map(|t| Self::file(p, &join(&c.paths_dir, &t.replace('*', star))?)) {
                    return vec![ImportTarget::File(f)];
                }
            }
            if let Some(f) = c.base.as_ref().and_then(|b| Self::file(p, &join(b, s)?)) { return vec![ImportTarget::File(f)]; }
        }
        let mut own = std::iter::successors(Some(dir_of(from)), |d| (!d.is_empty()).then(|| dir_of(d))).filter_map(|d| self.manifests.get_key_value(d));
        if s.starts_with('#') {
            let Some((dir, v)) = own.next() else { return vec![] };
            let Some((to, star)) = entry(&v["imports"], s) else { return vec![] };
            return file(leads(to).into_iter().find_map(|t| Self::file(p, &join(dir, &t.replace('*', star))?)));
        }
        let n = if s.starts_with('@') { 2 } else { 1 };
        let name = s.split('/').take(n).collect::<Vec<_>>().join("/");
        // `"ui": "workspace:@repo/ui@*"`, `"ui": "file:../ui"`: another name.
        let called = own.find_map(|(d, v)| {
            let to = ["dependencies", "devDependencies", "peerDependencies"].iter().find_map(|k| v[*k][&name].as_str())?;
            if let Some(path) = to.strip_prefix("file:").or_else(|| to.strip_prefix("link:")) { return join(d, path).filter(|x| self.manifests.contains_key(x)); }
            let t = to.strip_prefix("workspace:").or_else(|| to.strip_prefix("npm:"))?;
            self.called(from, &t[..t.rfind('@').filter(|i| *i > 0).unwrap_or(t.len())]).first().map(|d| d.to_string())
        });
        if let Some(f) = called.as_ref().into_iter().chain(self.called(from, &name)).find_map(|dir| self.package(p, dir, s[name.len()..].trim_start_matches('/'))) { return vec![ImportTarget::File(f)]; }
        let manager = if s.starts_with("node:") { "node" } else { "npm" };
        vec![ImportTarget::Package { manager: manager.into(), name: name.trim_start_matches("node:").into() }]
    }
}
