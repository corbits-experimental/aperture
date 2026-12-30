//! Rust: extraction and module resolution.

mod flow;

use aperture_model::*;
use aperture_module_api::tree_sitter::{Node, Tree};
use aperture_module_api::*;
use aperture_syntax_kit::{self as kit, *};
use std::collections::{BTreeMap, BTreeSet};

pub struct Rust;
struct RustRules;

impl LanguageModule for Rust {
    fn predicates(&self) -> Vec<GraphPredicate> {
        vec![GraphPredicate {
            import_local: None,
            schema: PredicateSchema::new("rust.trait_impl", "implements_trait", &["type","type"], None),
            compute: |g, progress| {
                let mut rows = vec![];
                for (i, n) in g.symbols().filter(|(_, n)| n.lang() == "rust") {
                    progress.check()?;
                    let is_type = |j| SymbolKind::parse(g.at(j).sub()).is_some_and(|k| k.is_type());
                    // The resolver normally attaches the edge to the receiver.
                    // Some views retain the separate impl node.
                    for (edge, j) in g.out(i).filter(|(e,j)| e.best() && e.kind == EdgeKind::Implements && g.at(*j).sub() == "trait") {
                        let mut record = |t, confidence| {
                            let mut row = Assertion::new(vec![g.at(t).id.to_string(),g.at(j).id.to_string()], ());
                            row.certain = confidence > Confidence::Heuristic;
                            row.evidence.insert(format!("{}:{} {} {:?}",edge.path(),edge.line,edge.view().as_str(),confidence));
                            rows.push(row);
                        };
                        if is_type(i) {
                            record(i, edge.confidence());
                        } else if n.sub() == "impl" {
                            for (target,t) in g.out(i).filter(|(e,t)| e.best() && e.kind.is_use() && *t != j && g.at(*t).name() == n.name() && is_type(*t)) {
                                record(t, edge.confidence().min(target.confidence()));
                            }
                        }
                    }
                }
                Ok(PredicateBatch::complete("resolved Rust impl blocks with a project type and trait",rows))
            },
        }]
    }
    fn id(&self) -> &'static str { "rust" }
    fn version(&self) -> u32 { 12 }
    fn extension(&self, name: &str) -> Option<&'static str> { matches!(name, "rust" | "rs").then_some("rs") }
    /// `mod tests` beside the code it tests.
    fn is_test(&self, n: &aperture_model::Node<'_>) -> bool { n.qname().split('.').rev().skip(1).any(|p| matches!(p, "tests" | "test")) || n.sub() == "module" && matches!(n.name(), "tests" | "test") }
    fn extensions(&self) -> &'static [&'static str] { &["rs"] }
    fn config_files(&self) -> &[&'static str] { &["Cargo.toml"] }
    fn parse(&self, _: &str, src: &str) -> Option<Tree> { kit::parse(&tree_sitter_rust::LANGUAGE.into(), src) }
    fn extract(&self, path: &str, src: &str, tree: &Tree, limits: &Limits) -> FileFacts { kit::extract(&RustRules, path, src, tree, limits) }
    fn packages(&self, p: &dyn ProjectView) -> Vec<Package> {
        p.paths().iter().filter(|f| f.as_str() == "Cargo.toml" || f.ends_with("/Cargo.toml")).filter_map(|f| {
            let (dir, v) = (dir_of(f), p.read(f)?.parse::<toml::Table>().ok()?);
            let name = v.get("package")?.get("name")?.as_str()?.to_string();
            let lib = v.get("lib");
            let file = join(dir, lib.and_then(|l| l.get("path")).and_then(|x| x.as_str()).unwrap_or("src/lib.rs")).filter(|f| p.exists(f));
            // Without a library it is a program, or its files are not here.
            let entries = match file {
                Some(file) => Some(vec![Entry { file, ..Default::default() }]),
                None if lib.is_none() && (v.contains_key("bin") || p.exists(&join(dir, "src/main.rs")?) || p.paths().iter().any(|x| inside(x, &join(dir, "src/bin").unwrap_or_default()))) => Some(vec![]),
                None => None,
            };
            let private = match v.get("package")?.get("publish") { Some(toml::Value::Boolean(b)) => !b, Some(toml::Value::Array(a)) => a.is_empty(), _ => false };
            Some(Package { dir: dir.into(), name, language: "rust", entries, private })
        }).collect()
    }
    fn semantics(&self) -> &'static Semantics { &SEMANTICS }
    fn resolver(&self, p: &dyn ProjectView) -> std::sync::Arc<dyn ImportResolver> { std::sync::Arc::new(RustResolver::new(p)) }
    fn tokens(&self, path: &str, src: &str) -> Vec<(Span, u64)> { self.parse(path, src).map(|t| kit::tokens(&RustRules, src, &t)).unwrap_or_default() }
    fn frames(&self) -> &'static [(&'static str, &'static str)] { &[("", ""), ("fn _f() {\n", "\n}"), ("impl _T {\n", "\n}"), ("fn _f() { match _x {\n", "\n} }"), ("struct _S {\n", "\n}")] }
    fn opaque(&self) -> Option<(&'static str, &'static [(&'static str, &'static str)])> { Some(("token_tree", &[("fn _f() { _m(", "\n) }"), ("fn _f() {\n", "\n}"), ("", "")])) }
    fn vocabulary(&self) -> &'static Vocabulary { &VOCAB }
    fn library(&self) -> &'static str { include_str!("library.txt") }
}
static SEMANTICS: Semantics = Semantics {
    instance: &["self"], class: &["Self"], roots: &["crate", "self", "super", "$crate"], separator: "::",
    index_files: &["mod"], settings: &["toml"], visibility: &["pub"],
    separate_names: true, sees_through: true, modules_are_values: false, unit_types: true,
    ..Semantics::DEFAULT
};
static VOCAB: Vocabulary = Vocabulary {
    functions: &["function_item", "closure_expression"],
    branches: &["if_expression", "for_expression", "while_expression", "loop_expression", "match_arm", "try_expression"],
    nesting: &["if_expression", "for_expression", "while_expression", "loop_expression", "match_expression", "closure_expression"],
    loops: &["for_expression", "while_expression", "loop_expression"],
    binary: &["binary_expression", "let_chain"],
    short_circuit: &["&&", "||"],
    calls: &["call_expression", "macro_invocation"],
    allocations: &[("call_expression", "Box::new"), ("call_expression", "Rc::new"), ("call_expression", "Arc::new"), ("call_expression", "with_capacity"),
        ("call_expression", ".to_string"), ("call_expression", ".to_owned"), ("call_expression", ".to_vec"), ("call_expression", ".clone"),
        ("call_expression", ".collect"), ("call_expression", "String::from"), ("macro_invocation", "vec!"), ("macro_invocation", "format!")],
    parameters: &["parameter", "self_parameter"],
    optional: &[],
    by_name: (&[], &[]),
    flow: &flow::FLOW,
    models: include_str!("models.txt"),
    implicit: &[],
    inert: &[],
};

fn unraw(name: &str) -> &str { name.strip_prefix("r#").unwrap_or(name) }
/// The attributes before a definition, last one first.
fn attributes<'t>(n: Node<'t>) -> impl Iterator<Item = Node<'t>> {
    std::iter::successors(n.prev_named_sibling(), |x| x.prev_named_sibling()).take_while(|x| x.kind() == "attribute_item" || x.kind().ends_with("comment")).filter(|x| x.kind() == "attribute_item")
}
/// Is this a new name that `let`, `if let` or `for` makes? What it hides is
/// still there until then, but not meant.
fn binds<'t>(at: Path<'_, 't>, n: Node<'t>, src: &str) -> bool {
    if kit::text(n, src).starts_with(char::is_uppercase) { return false; }
    let mut x = n;
    while let Some(p) = at.parent(x) {
        match p.kind() {
            "let_declaration" | "let_condition" | "for_expression" => return p.child_by_field_name("pattern") == Some(x),
            "field_pattern" => {}
            k if k.ends_with("_pattern") && p.child_by_field_name("type") != Some(x) => {}
            _ => return false,
        }
        x = p;
    }
    false
}
/// What stands before `.name` among tokens, `a.b`, or `?`.
fn before_dot(n: Node, src: &str) -> String {
    let mut v = vec![];
    let mut x = n.prev_sibling();
    while let Some(dot) = x.filter(|s| kit::text(*s, src) == ".") {
        let Some(name) = dot.prev_sibling().filter(|s| matches!(s.kind(), "identifier" | "self")) else { return "?".into() };
        v.push(kit::text(name, src));
        x = name.prev_sibling();
    }
    if v.is_empty() || x.is_some_and(|s| matches!(kit::text(s, src), "::" | "?")) { return "?".into(); }
    v.reverse();
    v.join(".")
}
fn is_pub(n: Node) -> bool { children(n).any(|c| c.kind() == "visibility_modifier") }
/// `pub`, and not only `pub(crate)` or the like.
fn wide(n: Node) -> bool { children(n).any(|c| c.kind() == "visibility_modifier" && c.child_count() == 1) }
/// Before a path that starts with the name of a module written beside it, though
/// it does not say so with `self::`. No code can say this.
const BESIDE: &str = "self::self::";
/// Does the module that `n` is in have one of this name, written in place?
fn beside(n: Node, name: &str, src: &str) -> bool {
    let has = |p: Node| children(p).any(|m| m.kind() == "mod_item" && m.child_by_field_name("body").is_some() && m.child_by_field_name("name").is_some_and(|x| kit::text(x, src) == name));
    let mut p = n.parent();
    while let Some(x) = p {
        // One that is in a function hides it, and no path leads there.
        if has(x) { return x.kind() != "block"; }
        if x.parent().is_none_or(|m| m.kind() == "mod_item") { return false; }
        p = x.parent();
    }
    false
}
/// Is this written in an `impl` of a trait?
fn implements(n: Node) -> bool { ancestor(Path(&[]), n, &["impl_item"]).is_some_and(|i| i.child_by_field_name("trait").is_some()) }
/// `Vec<Foo>` → `Vec`, `a::B<T>` → `B`, `&mut C` → `C`.
fn type_name<'t>(n: Node<'t>) -> Option<Node<'t>> {
    match n.kind() {
        "type_identifier" | "primitive_type" => Some(n),
        "scoped_type_identifier" => n.child_by_field_name("name"),
        _ => n.child_by_field_name("type").or_else(|| n.named_child(0)).and_then(type_name),
    }
}

/// Whether a name, or a path that ends in it, is what a call calls.
fn is_called<'t>(at: Path<'_, 't>, n: Node<'t>) -> bool {
    let n = at.parent(n).filter(|g| g.kind() == "generic_function").unwrap_or(n);
    at.parent(n).is_some_and(|g| g.kind() == "call_expression" && g.child_by_field_name("function").is_some_and(|f| f.id() == n.id()))
}
fn call_or_read(call: bool) -> RefKind { if call { RefKind::Call } else { RefKind::Read } }
/// Bounds and the trait of an impl are more than a use of a type.
fn type_role<'t>(at: Path<'_, 't>, n: Node<'t>) -> RefKind {
    let mut c = n;
    while let Some(y) = at.parent(c) {
        match y.kind() {
            "scoped_type_identifier" | "generic_type" => c = y,
            "impl_item" if y.child_by_field_name("trait").is_some_and(|t| t.id() == c.id()) => return RefKind::Implements,
            "trait_bounds" if at.parent(y).is_some_and(|g| g.kind() == "trait_item") => return RefKind::Extends,
            _ => break,
        }
    }
    RefKind::Type
}
/// What stands before the last `::`.
fn path_before(n: Node, src: &str) -> Option<String> {
    let q = squash(kit::text(n.child_by_field_name("path")?, src)).replace("r#", "");
    // `<Cup as Show>::show`: what the trait has.
    let q = q.strip_prefix('<').map_or(q.as_str(), |r| { let r = r.trim_end_matches('>'); r.split_once(" as ").map_or(r, |x| x.1) });
    Some(q.split('<').next().unwrap_or("").trim_end_matches(':').to_string()).filter(|q| !q.is_empty())
}
/// A field of what is written out or taken apart here.
fn field_of<'t>(at: Path<'_, 't>, f: Node<'t>, src: &str) -> Option<Ref> {
    let mut around = at.parent(f)?;
    if around.kind() == "field_initializer_list" { around = at.parent(around)?; }
    let of = around.child_by_field_name("name").or_else(|| around.child_by_field_name("type"))?;
    Some(Ref { kind: RefKind::Read, qualifier: Some(format!(": {}", kit::text(of, src).replace("::<", "<"))) })
}
/// Inside macro arguments the grammar sees only tokens.
fn in_tokens(n: Node, src: &str) -> Option<Ref> {
    let (prev, next) = (n.prev_sibling(), n.next_sibling());
    let kind = call_or_read(next.is_some_and(|s| s.kind() == "token_tree" && kit::text(s, src).starts_with('(')));
    let after = next.map_or("", |s| kit::text(s, src));
    match prev.map(|s| kit::text(s, src)) {
        Some(".") => (after != "::").then(|| Ref { kind, qualifier: Some(before_dot(n, src)) }),
        Some("::") => Some(Ref { kind, qualifier: prev.and_then(|s| s.prev_sibling()).map(|s| kit::text(s, src).to_string()) }),
        _ if after == "!" => Some(Ref { kind: RefKind::Call, qualifier: Some(MACROS.into()) }),
        _ => Some(Ref { kind, qualifier: None }),
    }
}
fn identifier<'t>(at: Path<'_, 't>, n: Node<'t>, p: Node<'t>, src: &str) -> Option<Ref> {
    match p.kind() {
        "scoped_identifier" if p.child_by_field_name("name").is_some_and(|x| x.id() == n.id()) => Some(Ref { kind: call_or_read(is_called(at, p)), qualifier: path_before(p, src) }),
        "scoped_identifier" => Some(Ref { kind: RefKind::Read, qualifier: None }),
        "macro_invocation" => Some(Ref { kind: RefKind::Call, qualifier: Some(MACROS.into()) }),
        "attribute" | "meta_item" | "lifetime" | "label" => None,
        "token_tree" => in_tokens(n, src),
        _ => (!binds(at, n, src)).then(|| Ref { kind: call_or_read(is_called(at, n)), qualifier: None }),
    }
}

impl RustRules {
    fn named<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str) -> Option<Ref> {
        let p = at.parent(n)?;
        match n.kind() {
            "shorthand_field_identifier" => field_of(at, p, src),
            "field_identifier" => match p.kind() {
                "field_initializer" | "field_pattern" => field_of(at, p, src),
                "field_expression" => {
                    let v = kit::text(p.child_by_field_name("value")?, src);
                    let q = if v.len() <= 80 && !v.starts_with(|c: char| c.is_ascii_digit()) && v.chars().all(|c| c.is_alphanumeric() || "_.".contains(c)) { v.to_string() } else { "?".into() };
                    Some(Ref { kind: call_or_read(is_called(at, p)), qualifier: Some(q) })
                }
                _ => None,
            },
            "type_identifier" => {
                let scoped = p.kind() == "scoped_type_identifier" && p.child_by_field_name("name").is_some_and(|x| x.id() == n.id());
                Some(Ref { kind: type_role(at, n), qualifier: if scoped { path_before(p, src) } else { None } })
            }
            "identifier" => identifier(at, n, p, src),
            _ => None,
        }
    }
}
/// In the signature of a function of a module: is something of this name
/// written or imported in the body? The signature does not see that.
fn only_in_body<'t>(at: Path<'_, 't>, n: Node<'t>, name: &str, src: &str) -> bool {
    let Some(f) = ancestor(at, n, &["function_item", "block"]).filter(|f| f.kind() == "function_item") else { return false };
    let Some(b) = f.child_by_field_name("body").filter(|b| n.end_byte() <= b.start_byte()) else { return false };
    let has = |c: Node| match c.kind() {
        "use_declaration" => kit::text(c, src).split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|w| w == name),
        k => k.ends_with("_item") && c.child_by_field_name("name").is_some_and(|x| kit::text(x, src) == name),
    };
    !matches!(name, "" | "self" | "Self" | "super" | "crate") && children(b).any(has) && ancestor(at, f, &["block"]).is_none()
}
impl Rules for RustRules {
    fn lang(&self) -> &'static str { "rust" }
    fn types(&self) -> kit::Types {
        use kit::Pat::*;
        kit::Types {
            dialect: kit::Dialect::Rust,
            holds: &[("let_declaration", "pattern", "type", "value"), ("parameter", "pattern", "type", ""), ("field_declaration", "name", "type", ""), ("assignment_expression", "left", "", "right"), ("let_condition", "pattern", "", "value"),
                ("const_item", "name", "type", ""), ("static_item", "name", "type", "")],
            each: &[("for_expression", "pattern", "value")], arms: &[("match_arm", "pattern", "match_expression", "value")],
            patterns: &[("mut_pattern", Same("")), ("ref_pattern", Same("")), ("reference_pattern", Same("")), ("match_pattern", Same("0")), ("or_pattern", Same("0")), ("captured_pattern", Same("0")),
                ("tuple_pattern", Row), ("tuple_struct_pattern", Of("type")), ("struct_pattern", Of("type"))],
            hands_on: &["Some", "Ok", "Arc::new", "Rc::new", "Box::new", "Mutex::new", "RwLock::new", "RefCell::new", "Cell::new", "Arc::clone", "Rc::clone", "Cow::Borrowed", "Cow::Owned", "std::mem::take", "mem::take"],
            makes: &[("struct_expression", "name"), ("type_cast_expression", "type")], members: &[("field_expression", "value", "field"), ("scoped_identifier", "path", "name")], calls: &[("call_expression", "function", "arguments")],
            elements: &[("index_expression", "0")], operators: &[("+", "add"), ("-", "sub"), ("*", "mul"), ("/", "div"), ("%", "rem"), ("&", "bitand"), ("|", "bitor"), ("^", "bitxor"), ("<<", "shl"), (">>", "shr")],
            values: &[("string_literal", "str"), ("raw_string_literal", "str"), ("char_literal", "char"), ("boolean_literal", "bool"), ("integer_literal", ""), ("float_literal", "")], lists: &["array_expression"], settles: &["await_expression", "try_expression"],
            choices: &[("binary_expression", ""), ("match_expression", "body"), ("match_block", "*"), ("match_arm", "value"), ("if_expression", "consequence"), ("block", ""), ("unsafe_block", ""), ("else_clause", "")], aliases: &[("type_item", "type"), ("associated_type", ""), ("impl_item", "type")],
            rows: &["ordered_field_declaration_list"], generics: &["type_parameters", "where_clause"], literals: &["closure_expression"],
            functions: &["function_item", "closure_expression", "function_signature_item"], result: "return_type", returns: "return_expression", same: &["parenthesized_expression", "reference_expression", "unary_expression", "mut_pattern"],
            gives: &["default"], this: &["self"], ..Default::default()
        }
    }
    fn defs<'t>(&self, _: Path<'_, 't>, n: Node<'t>, _: &str, parent: Option<SymbolKind>, out: &mut Vec<Def<'t>>) {
        let field = |f: &str| n.child_by_field_name(f);
        let member = matches!(parent, Some(SymbolKind::Impl | SymbolKind::Trait));
        let (kind, name) = match n.kind() {
            "function_item" | "function_signature_item" => (if member { SymbolKind::Method } else { SymbolKind::Function }, field("name")),
            "struct_item" | "union_item" => (SymbolKind::Struct, field("name")),
            "enum_item" => (SymbolKind::Enum, field("name")),
            "enum_variant" => (SymbolKind::EnumMember, field("name")),
            "field_declaration" => (SymbolKind::Field, field("name")),
            "trait_item" => (SymbolKind::Trait, field("name")),
            "type_item" | "associated_type" => (SymbolKind::TypeAlias, field("name")),
            "const_item" => (SymbolKind::Constant, field("name")),
            "static_item" => (SymbolKind::Variable, field("name")),
            "mod_item" => (SymbolKind::Module, field("name")),
            "macro_definition" => (SymbolKind::Macro, field("name")),
            "impl_item" => (SymbolKind::Impl, field("type").and_then(type_name)),
            _ => return,
        };
        if let Some(name) = name {
            let exported = is_pub(n) || matches!(kind, SymbolKind::EnumMember | SymbolKind::Impl | SymbolKind::Macro) || parent == Some(SymbolKind::Trait);
            out.push(Def { kind, name, name_text: None, owner: None, outer: n, params: field("parameters"), body: field("body"), exported });
        }
    }
    fn public(&self, d: &Def, within: Option<&DefFact>, src: &str) -> bool {
        match d.kind {
            SymbolKind::EnumMember | SymbolKind::Impl => true,
            // It then belongs to the crate, wherever it is written.
            SymbolKind::Macro => { attributes(d.outer).any(|a| kit::text(a, src).contains("macro_export")) }
            // What a trait has is as public as the trait.
            _ => wide(d.outer) || within.is_some_and(|w| w.kind == SymbolKind::Trait || w.kind == SymbolKind::Impl && implements(d.outer) || w.kind == SymbolKind::EnumMember),
        }
    }
    fn imports(&self, n: Node, src: &str, out: &mut Vec<ImportFact>) {
        match n.kind() {
            "mod_item" if n.child_by_field_name("body").is_none() => if let Some(name) = n.child_by_field_name("name") {
                let t = unraw(kit::text(name, src)).to_string();
                // `#[path = "x.rs"] mod y;`
                let path = n.prev_named_sibling().filter(|p| p.kind() == "attribute_item").and_then(|p| {
                    let a = kit::text(p, src);
                    a.contains("path").then(|| a.split('"').nth(1).map(String::from)).flatten()
                });
                let mut names = vec![ImportedName { name: "*".into(), alias: t.clone() }];
                // Its macros are known from here on, by their names alone.
                if attributes(n).any(|a| kit::text(a, src).contains("macro_use")) { names.push(ImportedName { name: MACROS.into(), alias: MACROS.into() }); }
                out.push(ImportFact { specifier: path.unwrap_or(t), mechanism: ImportMechanism::Mod, names, span: span(n), in_def: None, exported: true, public: wide(n), hidden: !is_pub(n) });
            },
            "use_declaration" => {
                let mut leaves = Vec::new();
                if let Some(a) = n.child_by_field_name("argument") { use_tree(a, String::new(), src, &mut leaves); }
                // Child modules see private imports too (`use super::*`), and code
                // elsewhere that names one does not compile, so follow them all.
                let exported = ancestor(Path(&[]), n, &["function_item"]).is_none();
                for (mut prefix, name, alias) in leaves {
                    // `use kind::*` may mean the module that stands beside it.
                    let first = prefix.split("::").next().unwrap_or("");
                    if !matches!(first, "" | "crate" | "self" | "super" | "std" | "core" | "alloc" | "$crate") && beside(n, first, src) { prefix.insert_str(0, BESIDE); }
                    out.push(ImportFact { specifier: prefix, mechanism: ImportMechanism::Use, names: vec![ImportedName { name, alias }], span: span(n), in_def: None, exported, public: exported && wide(n), hidden: !is_pub(n) });
                }
            }
            _ => {}
        }
    }
    fn locals<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str, out: &mut Vec<Local>) {
        let end = |s: Node| Span::new(n.end_byte(), s.end_byte());
        let (pattern, scope) = match n.kind() {
            "let_declaration" => (n.child_by_field_name("pattern"), at.parent(n).map(end)),
            "parameter" => (n.child_by_field_name("pattern"), ancestor(at, n, VOCAB.functions).map(span)),
            "closure_parameters" => (Some(n), at.parent(n).map(span)),
            "for_expression" => (n.child_by_field_name("pattern"), n.child_by_field_name("body").map(span)),
            // Not what the guard after `if` uses.
            "match_arm" => (n.child_by_field_name("pattern").and_then(|p| children(p).next()), Some(span(n))),
            "let_condition" => (n.child_by_field_name("pattern"), ancestor(at, n, &["if_expression", "while_expression", "match_arm"]).map(end)),
            "type_parameter" | "constrained_type_parameter" | "optional_type_parameter" => (Some(n), at.parent(n).and_then(|p| at.parent(p)).map(span)),
            "type_parameters" => {
                if let Some(s) = at.parent(n) {
                    let mut v = Vec::new();
                    for c in children(n) { if c.kind() == "type_identifier" { v.push(c) } }
                    out.extend(v.into_iter().map(|x| Local { name: kit::text(x, src).into(), scope: span(s) }));
                }
                return;
            }
            _ => return,
        };
        let (Some(p), Some(scope)) = (pattern, scope) else { return };
        if n.kind().contains("type_parameter") {
            if let Some(x) = p.child_by_field_name("name").or_else(|| p.named_child(0)) { out.push(Local { name: kit::text(x, src).into(), scope }); }
            return;
        }
        let mut v = Vec::new();
        leaves(p, &["identifier", "shorthand_field_identifier"], &mut v);
        // In patterns, capitalized names are constants or variants, not bindings.
        out.extend(v.into_iter().filter(|x| !kit::text(*x, src).starts_with(char::is_uppercase))
            .filter(|x| at.parent(*x).is_none_or(|q| q.kind() != "scoped_identifier"))
            .map(|x| Local { name: kit::text(x, src).into(), scope }));
    }
    fn reference<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str) -> Option<Ref> {
        let mut r = self.named(at, n, src)?;
        if matches!(n.kind(), "type_identifier" | "identifier") {
            let head = r.qualifier.as_deref().map_or(kit::text(n, src), |q| q.split("::").next().unwrap_or(""));
            if only_in_body(at, n, head, src) { r.qualifier = Some(r.qualifier.map_or("self".into(), |q| format!("self::{q}"))); }
        }
        Some(r)
    }
    fn plain<'a>(&self, name: &'a str) -> &'a str { unraw(name) }
    fn on_the_way<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str) -> Option<Ref> {
        let mut prefix = String::new();
        let mut x = n;
        while let Some(p) = at.parent(x) {
            let before = match p.kind() {
                "scoped_identifier" if p.child_by_field_name("name") == Some(x) => p.child_by_field_name("path"),
                "scoped_use_list" if p.child_by_field_name("list") == Some(x) => p.child_by_field_name("path"),
                "use_as_clause" if p.child_by_field_name("alias") == Some(x) => return None,
                "scoped_identifier" | "scoped_use_list" | "use_as_clause" | "use_list" | "use_wildcard" => None,
                "use_declaration" => return Some(Ref { kind: RefKind::Read, qualifier: (!prefix.is_empty()).then(|| prefix.replace("r#", "")) }),
                _ => return None,
            };
            if let Some(b) = before { prefix = if prefix.is_empty() { kit::text(b, src).into() } else { format!("{}::{prefix}", kit::text(b, src)) }; }
            x = p;
        }
        None
    }
    /// `let b: B = a.into()` runs `B::from`, and so does an `into` whose value
    /// a function gives back that says it gives a `B`.
    fn runs<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str) -> Option<(&'static str, String)> {
        if kit::text(n, src) != "into" { return None; }
        let call = ancestor(at, n, &["call_expression"])?;
        let mut around = at.parent(call)?;
        let of = match around.kind() {
            "let_declaration" => around.child_by_field_name("type")?,
            "return_expression" | "block" => {
                if around.kind() == "block" && around.named_child(around.named_child_count().checked_sub(1)? as u32)?.id() != call.id() { return None; }
                around = if around.kind() == "block" { at.parent(around)? } else { ancestor(at, around, VOCAB.functions)? };
                around.child_by_field_name("return_type").filter(|_| around.kind() == "function_item")?
            }
            _ => return None,
        };
        (of.kind() == "type_identifier" && kit::text(of, src) != "Self").then(|| ("from", kit::text(of, src).to_string()))
    }
    fn spelled<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str, out: &mut Vec<(Span, Ref)>) {
        if !n.kind().ends_with("string_literal") { return; }
        let Some(tokens) = at.parent(n).filter(|p| p.kind() == "token_tree") else { return };
        let Some(around) = at.parent(tokens) else { return };
        let (start, s) = (n.start_byte(), kit::text(n, src));
        let mut add = |from: usize, name: &str, kind, qualifier: Option<String>| out.push((Span::new(start + from, start + from + name.len()), Ref { kind, qualifier }));
        match around.kind() {
            // `format!("{WIDTH:>width$}")`
            "macro_invocation" if around.child_by_field_name("macro").is_some_and(|m| FORMATS.contains(&kit::text(m, src).rsplit("::").next().unwrap_or(""))) => for (from, name) in inline_arguments(s) { add(from, name, RefKind::Read, None); },
            // `#[serde(default = "a::b")]`
            "attribute" => {
                let word = |n: Option<Node<'t>>| n.map_or("", |n| kit::text(n, src));
                let eq = n.prev_sibling();
                let kind = match word(eq.and_then(|e| e.prev_sibling())) { "default" | "with" | "serialize_with" | "deserialize_with" | "skip_serializing_if" | "getter" => RefKind::Read, "from" | "try_from" | "into" | "remote" => RefKind::Type, _ => return };
                let path = s.trim_matches('"');
                if word(eq) != "=" || path.is_empty() || !path.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | ':')) { return; }
                let (of, name) = path.rsplit_once("::").map_or((None, path), |(a, b)| (Some(a.to_string()), b));
                add(1 + path.len() - name.len(), name, kind, of);
            }
            _ => {}
        }
    }
    fn is_attribute(&self, k: &str) -> bool { k == "attribute_item" }
    fn is_identifier(&self, k: &str) -> bool { matches!(k, "identifier" | "type_identifier" | "field_identifier" | "shorthand_field_identifier") }
}

/// Macros whose text can name what it shows.
const FORMATS: [&str; 26] = ["format", "print", "println", "eprint", "eprintln", "write", "writeln", "format_args", "panic", "assert", "assert_eq", "assert_ne", "debug_assert", "debug_assert_eq", "debug_assert_ne", "unreachable", "todo", "unimplemented", "trace", "debug", "info", "warn", "error", "bail", "anyhow", "ensure"];
/// The names in `{name}`, `{name:?}` and `{:>name$}`, with where they start.
fn inline_arguments(s: &str) -> Vec<(usize, &str)> {
    let name = |x: &str| x.starts_with(|c: char| c.is_alphabetic() || c == '_') && x.chars().all(|c| c.is_alphanumeric() || c == '_');
    let (mut out, mut at) = (vec![], 0);
    while let Some(open) = s[at..].find('{').map(|i| at + i + 1) {
        at = open;
        if s[at..].starts_with('{') { at += 1; continue; }
        let Some(end) = s[at..].find('}').map(|i| at + i) else { break };
        let (first, how) = s[at..end].split_once(':').unwrap_or((&s[at..end], ""));
        if name(first.trim_end()) { out.push((at, first.trim_end())); }
        // Width and precision: `>width$.digits$`.
        for (dollar, _) in how.match_indices('$') {
            let from = how[..dollar].rfind(|c: char| !(c.is_alphanumeric() || c == '_')).map_or(0, |i| i + how[i..].chars().next().map_or(1, char::len_utf8));
            if name(&how[from..dollar]) { out.push((end - how.len() + from, &how[from..dollar])); }
        }
        at = end + 1;
    }
    out
}

fn use_tree(n: Node, prefix: String, src: &str, out: &mut Vec<(String, String, String)>) {
    let t = |n: Node| kit::text(n, src).replace("r#", "");
    let join = |a: &str, b: &str| if a.is_empty() { b.to_string() } else if b.is_empty() { a.to_string() } else { format!("{a}::{b}") };
    match n.kind() {
        "scoped_use_list" => {
            let p = join(&prefix, &n.child_by_field_name("path").map(t).unwrap_or_default());
            if let Some(l) = n.child_by_field_name("list") { children(l).for_each(|c| use_tree(c, p.clone(), src, out)); }
        }
        "use_list" => children(n).for_each(|c| use_tree(c, prefix.clone(), src, out)),
        "use_wildcard" => out.push((join(&prefix, &n.named_child(0).map(t).unwrap_or_default()), "*".into(), String::new())),
        "use_as_clause" => {
            let full = join(&prefix, &n.child_by_field_name("path").map(t).unwrap_or_default());
            // `use a::{self as b}`.
            let full = full.strip_suffix("::self").map(String::from).unwrap_or(full);
            let (p, name) = full.rsplit_once("::").map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((String::new(), full));
            out.push((p, name, n.child_by_field_name("alias").map(t).unwrap_or_default()));
        }
        "self" if !prefix.is_empty() => {
            let (p, name) = prefix.rsplit_once("::").map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((String::new(), prefix.clone()));
            out.push((p, name.clone(), name));
        }
        _ => {
            let full = join(&prefix, &t(n));
            let (p, name) = full.rsplit_once("::").map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((String::new(), full));
            out.push((p, name.clone(), name));
        }
    }
}

/// Of folders with a package of the same name, the one nearest to `dir`.
fn nearest<'a, T>(dir: &str, all: impl Iterator<Item = (&'a str, T)>) -> Option<T> {
    let near = |d: &str| d.split('/').zip(dir.split('/')).take_while(|(a, b)| a == b).count();
    all.min_by_key(|(d, _)| (std::cmp::Reverse(near(d)), d.matches('/').count(), *d)).map(|x| x.1)
}
/// A folder and those around it, nearest first.
fn up(dir: &str) -> impl Iterator<Item = &str> { std::iter::successors(Some(dir), |d| (!d.is_empty()).then(|| dir_of(d))) }

struct RustResolver {
    /// Crate name as written in code → crate root file.
    crates: BTreeMap<String, Vec<String>>,
    /// What one crate calls another, where that is not its name: folder of the
    /// manifest and name → crate root file.
    called: BTreeMap<String, BTreeMap<String, String>>,
    /// What the package of a manifest depends on, by folder and by name in code.
    needs: BTreeMap<String, BTreeSet<String>>,
    roots: Vec<String>,
    /// Module file → the file that declares it.
    parents: BTreeMap<String, String>,
    /// `#[path = "x.rs"] mod y;`: declaring file and module name → file.
    placed: BTreeMap<(String, String), String>,
    /// Files loaded that way look for their own modules beside themselves.
    beside: BTreeSet<String>,
}
impl RustResolver {
    fn new(p: &dyn ProjectView) -> Self {
        let mut r = RustResolver { crates: BTreeMap::new(), called: BTreeMap::new(), needs: BTreeMap::new(), roots: vec![], parents: BTreeMap::new(), placed: BTreeMap::new(), beside: BTreeSet::new() };
        let (mut manifests, mut packages) = (BTreeMap::new(), BTreeMap::new());
        for path in p.paths().iter().filter(|x| x.as_str() == "Cargo.toml" || x.ends_with("/Cargo.toml")) {
            let dir = dir_of(path);
            let Some(v) = p.read(path).and_then(|s| s.parse::<toml::Table>().ok()) else { continue };
            let v = &*manifests.entry(dir.to_string()).or_insert(v);
            let Some(package) = v.get("package").and_then(|x| x.get("name")).and_then(|x| x.as_str()) else { continue };
            let lib = v.get("lib");
            let file = lib.and_then(|l| l.get("path")).and_then(|x| x.as_str()).unwrap_or("src/lib.rs");
            let name = lib.and_then(|l| l.get("name")).and_then(|x| x.as_str()).unwrap_or(package).replace('-', "_");
            if let Some(f) = join(dir, file).filter(|f| p.exists(f)) { packages.insert(dir.to_string(), (package.to_string(), f.clone())); r.crates.entry(name).or_default().push(f.clone()); r.roots.push(f); }
        }
        for (dir, v) in &manifests {
            let shared = up(dir).find_map(|d| manifests.get(d)?.get("workspace")?.get("dependencies").map(|x| (d, x)));
            let tables = std::iter::once(v).chain(v.get("target").and_then(|t| t.as_table()).into_iter().flat_map(|t| t.values().filter_map(|x| x.as_table())));
            let mut called = BTreeMap::new();
            for (name, d) in tables.flat_map(|t| ["dependencies", "dev-dependencies", "build-dependencies"].iter().filter_map(|k| t.get(*k)?.as_table()).flatten()) {
                r.needs.entry(dir.clone()).or_default().insert(name.replace('-', "_"));
                let (at, d) = match shared.and_then(|(at, s)| Some((at, s.get(name)?))) { Some(s) if d.get("workspace").is_some() => s, _ => (dir.as_str(), d) };
                let get = |k: &str| d.get(k).and_then(|x| x.as_str());
                let package = get("package").unwrap_or(name);
                let there = get("path").and_then(|x| packages.get(&join(at, x)?)).filter(|x| x.0 == package);
                if let Some((_, f)) = there.or_else(|| nearest(dir, packages.iter().filter(|x| x.1.0 == package).map(|x| (x.0.as_str(), x.1)))) {
                    // Without a new name it is called what its library is.
                    let known = r.crates.iter().find(|c| c.1.contains(f)).map(|c| c.0.clone());
                    called.insert(if get("package").is_some() { name.replace('-', "_") } else { known.unwrap_or_else(|| name.replace('-', "_")) }, f.clone());
                }
            }
            r.called.insert(dir.clone(), called);
        }
        for f in p.paths().iter().filter(|f| f.ends_with(".rs")) {
            let (dir, name) = (dir_of(f), f.rsplit('/').next().unwrap_or(""));
            let d = dir.rsplit('/').next().unwrap_or("");
            // A folder of programs is one only where a package has it.
            let of_package = |d: &str| manifests.contains_key(d);
            if name == "main.rs" || name == "lib.rs" || name == "build.rs" && of_package(dir) || matches!(d, "tests" | "examples" | "benches") && of_package(dir_of(dir)) || d == "bin" && of_package(dir_of(dir_of(dir))) { r.roots.push(f.clone()); }
        }
        r.roots.sort();
        r.roots.dedup();
        for f in p.paths().iter().filter(|f| f.ends_with(".rs")) {
            for i in p.imports(f).iter().filter(|i| i.mechanism == ImportMechanism::Mod && i.specifier.ends_with(".rs")) {
                let (Some(to), Some(n)) = (join(dir_of(f), &i.specifier).filter(|t| t != f && p.exists(t)), i.names.first()) else { continue };
                r.parents.entry(to.clone()).or_insert_with(|| f.clone());
                r.beside.insert(to.clone());
                r.placed.insert((f.clone(), n.alias.clone()), to);
            }
        }
        for f in &r.beside.clone() {
            for i in p.imports(f).iter().filter(|i| i.mechanism == ImportMechanism::Mod && !i.specifier.ends_with(".rs")) {
                if let Some(to) = r.child(p, f, &i.specifier).filter(|t| t != f) { r.parents.entry(to).or_insert_with(|| f.clone()); }
            }
        }
        // Everything else follows the usual layout.
        for f in p.paths().iter().filter(|f| f.ends_with(".rs") && r.roots.binary_search(f).is_err()) {
            let home = if f.ends_with("/mod.rs") { dir_of(dir_of(f)) } else { dir_of(f) };
            let c = [format!("{home}/lib.rs"), format!("{home}/main.rs"), format!("{home}/mod.rs"), format!("{home}.rs")];
            if let Some(x) = c.iter().find(|x| *x != f && p.exists(x)) { r.parents.entry(f.clone()).or_insert_with(|| x.clone()); }
        }
        r
    }
    fn child(&self, p: &dyn ProjectView, of: &str, name: &str) -> Option<String> {
        if let Some(f) = self.placed.get(&(of.to_string(), name.to_string())) { return Some(f.clone()); }
        let d = dir_of(of);
        let stem = of.rsplit('/').next().unwrap_or("").trim_end_matches(".rs");
        let base = if stem == "mod" || self.beside.contains(of) || self.roots.binary_search(&of.to_string()).is_ok() { d.to_string() } else { join(d, stem)? };
        [join(&base, &format!("{name}.rs"))?, join(&base, &format!("{name}/mod.rs"))?].into_iter().find(|f| p.exists(f))
    }
    /// The crate that `from` calls by this name.
    fn named(&self, from: &str, name: &str) -> Option<&String> {
        up(dir_of(from)).find_map(|d| self.called.get(d)).and_then(|c| c.get(name)).or_else(|| nearest(dir_of(from), self.crates.get(name)?.iter().map(|f| (dir_of(f), f))))
    }
    fn root(&self, f: &str) -> String {
        let mut f = f.to_string();
        for _ in 0..64 { if self.roots.binary_search(&f).is_ok() { break; } match self.parents.get(&f) { Some(x) => f = x.clone(), None => break } }
        f
    }
}
impl ImportResolver for RustResolver {
    fn within(&self, outer: &str, inner: &str) -> bool {
        let mut f = inner;
        for _ in 0..64 {
            if f == outer { return true; }
            // Where a file belongs may be unknown; then nothing is ruled out.
            let Some(up) = self.parents.get(f) else { return self.roots.binary_search_by(|r| r.as_str().cmp(f)).is_err() };
            f = up;
        }
        true
    }
    fn from_top(&self, specifier: &str, inside: &[&str]) -> String {
        if specifier.starts_with(BESIDE) { return specifier.into(); }
        let segs: Vec<&str> = specifier.split("::").collect();
        let up = segs.iter().take_while(|s| **s == "super").count();
        if up == 0 && segs[0] != "self" { return specifier.into(); }
        if up > inside.len() { return segs[inside.len()..].join("::"); }
        let rest = &segs[up.max((segs[0] == "self") as usize)..];
        std::iter::once("self").chain(inside[..inside.len() - up].iter().copied()).chain(rest.iter().copied()).collect::<Vec<_>>().join("::")
    }
    fn resolve(&self, from: &str, i: &ImportFact, p: &dyn ProjectView) -> Vec<ImportTarget> {
        if i.mechanism == ImportMechanism::Mod {
            let f = if i.specifier.ends_with(".rs") { join(dir_of(from), &i.specifier).filter(|f| p.exists(f)) } else { self.child(p, from, &i.specifier) };
            return f.map(ImportTarget::File).into_iter().collect();
        }
        if let Some(path) = i.specifier.strip_prefix(BESIDE) {
            let first = path.split("::").next().unwrap_or("");
            let mut out = vec![ImportTarget::Within { file: from.into(), path: path.split("::").map(String::from).collect() }];
            // With a dependency of the same name this does not compile, unless
            // the module is only there when the dependency is not.
            if up(dir_of(from)).find_map(|d| self.needs.get(d)).is_some_and(|n| n.contains(first)) { out.extend(self.resolve(from, &ImportFact { specifier: path.into(), ..i.clone() }, p)); }
            return out;
        }
        let mut segs: Vec<&str> = i.specifier.split("::").filter(|s| !s.is_empty()).collect();
        // `use foo;` or `use foo::{self}`: the crate is the name itself.
        if segs.is_empty() && let Some(n) = i.names.first() { segs.push(&n.name); }
        let Some(first) = segs.first().copied() else { return vec![] };
        let mut cur = match first {
            "crate" | "$crate" => self.root(from),
            "self" => from.to_string(),
            "super" => self.parents.get(from).cloned().unwrap_or_else(|| from.to_string()),
            c => match self.named(from, c) {
                Some(f) => f.clone(),
                None => match self.child(p, from, c) {
                    Some(f) => f,
                    None if matches!(c, "std" | "core" | "alloc") => return vec![ImportTarget::Package { manager: "std".into(), name: c.into() }],
                    None if c.starts_with(char::is_lowercase) => return vec![ImportTarget::Package { manager: "cargo".into(), name: c.into() }],
                    None => return vec![ImportTarget::Within { file: from.into(), path: segs.iter().map(|s| s.to_string()).collect() }],
                },
            },
        };
        for (k, s) in segs.iter().enumerate().skip(1) {
            let next = if *s == "super" { self.parents.get(&cur).cloned() } else { self.child(p, &cur, s) };
            match next { Some(f) => cur = f, None => return vec![ImportTarget::Within { file: cur, path: segs[k..].iter().map(|s| s.to_string()).collect() }] }
        }
        // The imported name may itself be a module.
        vec![ImportTarget::File(cur)]
    }
}
