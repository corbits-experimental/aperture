//! Python: extraction and module resolution.

mod flow;

use aperture_model::*;
use aperture_module_api::tree_sitter::{Node, Tree};
use aperture_module_api::*;
use aperture_syntax_kit::{self as kit, *};

pub struct Python;
struct PyRules;
impl LanguageModule for Python {
    fn id(&self) -> &'static str { "python" }
    fn version(&self) -> u32 { 12 }
    fn extension(&self, name: &str) -> Option<&'static str> { matches!(name, "python" | "py").then_some("py") }
    fn extensions(&self) -> &'static [&'static str] { &["py", "pyi"] }
    fn parse(&self, _: &str, src: &str) -> Option<Tree> { kit::parse(&tree_sitter_python::LANGUAGE.into(), src) }
    fn extract(&self, path: &str, src: &str, tree: &Tree, limits: &Limits) -> FileFacts { kit::extract(&PyRules, path, src, tree, limits) }
    fn semantics(&self) -> &'static Semantics { &SEMANTICS }
    fn packages(&self, p: &dyn ProjectView) -> Vec<Package> {
        let mut dirs: Vec<&str> = p.paths().iter().filter(|f| matches!(f.rsplit('/').next(), Some("pyproject.toml" | "setup.py" | "setup.cfg"))).map(|f| dir_of(f)).collect();
        dirs.dedup();
        let mut out: Vec<Package> = dirs.iter().map(|d| Package { dir: d.to_string(), name: d.rsplit('/').next().unwrap_or("").into(), language: "python", entries: None, private: false }).collect();
        for f in p.paths().iter().filter(|f| f.ends_with(".py")) {
            let Some(k) = out.iter_mut().filter(|k| inside(f, &k.dir)).max_by_key(|k| k.dir.len()) else { continue };
            let inner = f[k.dir.len()..].trim_start_matches('/');
            let inner = inner.strip_prefix("src/").unwrap_or(inner);
            let mut parts: Vec<&str> = inner.trim_end_matches(".py").split('/').collect();
            let whole = parts.last() == Some(&"__init__");
            if whole { parts.pop(); }
            // What is installed is a package, not a script beside it.
            let top = &f[..f.len() - inner.len()];
            if parts.is_empty() || inner.find('/').is_none_or(|i| !p.exists(&format!("{top}{}/__init__.py", &inner[..i]))) { continue; }
            if parts.iter().any(|x| x.starts_with('_') || matches!(*x, "test" | "tests" | "testing" | "docs" | "examples" | "conftest")) { continue; }
            k.entries.get_or_insert_default().push(Entry { name: parts.join("."), file: f.clone(), all_imports: whole });
        }
        out
    }
    fn resolver(&self, p: &dyn ProjectView) -> std::sync::Arc<dyn ImportResolver> {
        // Source roots: the project, `src`, and the parents of top-level packages.
        let mut roots = vec![String::new(), "src".into()];
        for f in p.paths().iter().filter(|f| f.ends_with("/__init__.py")) {
            let up = dir_of(dir_of(f));
            if !p.exists(&format!("{up}/__init__.py")) && !roots.iter().any(|r| r == up) { roots.push(up.into()); }
        }
        std::sync::Arc::new(PyResolver { roots })
    }
    fn tokens(&self, path: &str, src: &str) -> Vec<(Span, u64)> { self.parse(path, src).map(|t| kit::tokens(&PyRules, src, &t)).unwrap_or_default() }
    fn frames(&self) -> &'static [(&'static str, &'static str)] { &[("", ""), ("match _x:\n    ", "")] }
    fn vocabulary(&self) -> &'static Vocabulary { &VOCAB }
    fn library(&self) -> &'static str { include_str!("library.txt") }
}
static SEMANTICS: Semantics = Semantics {
    instance: &["self"], class: &["cls", "Self"], parent: &["super", "super()"], constructor: Some("__init__"),
    index_files: &["__init__"], settings: &["toml", "cfg"], hidden: Some('_'),
    ancestors: Ancestors::Linear, parts_are_called: false, any_name: Some("__getattr__"),
    // Says more to a type checker; callers do nothing else.
    spellings: &[("@overload ", ""), ("@typing.overload ", ""), ("@t.overload ", "")],
    ..Semantics::DEFAULT
};
static VOCAB: Vocabulary = Vocabulary {
    functions: &["function_definition", "lambda"],
    branches: &["if_statement", "elif_clause", "for_statement", "while_statement", "except_clause", "except_group_clause", "conditional_expression", "case_clause", "for_in_clause", "if_clause"],
    nesting: &["if_statement", "for_statement", "while_statement", "except_clause", "except_group_clause", "conditional_expression", "match_statement", "lambda"],
    loops: &["for_statement", "while_statement", "for_in_clause"],
    binary: &["boolean_operator"],
    short_circuit: &["and", "or"],
    calls: &["call"],
    allocations: &[("list", ""), ("dictionary", ""), ("set", ""), ("list_comprehension", ""), ("dictionary_comprehension", ""), ("set_comprehension", ""),
        ("call", "list("), ("call", "dict("), ("call", ".copy"), ("call", "deepcopy")],
    parameters: &["identifier", "typed_parameter", "default_parameter", "typed_default_parameter", "list_splat_pattern", "dictionary_splat_pattern"],
    optional: &["default_parameter", "typed_default_parameter", "list_splat_pattern", "dictionary_splat_pattern"],
    by_name: (&["keyword_separator", "list_splat_pattern"], &["dictionary_splat_pattern"]),
    flow: &flow::FLOW,
    models: include_str!("models.txt"),
    implicit: &["__*__"],
    inert: &["object", "ABC", "Generic", "Protocol", "NamedTuple", "TypedDict"],
};
/// Modules that come with Python, of all versions 3.
const STANDARD: &str = include_str!("standard.txt");
/// Operators and the methods they run.
const OPERATORS: &[(&str, &str)] = &[("+", "__add__"), ("-", "__sub__"), ("*", "__mul__"), ("/", "__truediv__"), ("//", "__floordiv__"), ("%", "__mod__"), ("**", "__pow__"), ("@", "__matmul__"), ("|", "__or__"), ("&", "__and__"), ("^", "__xor__"), ("<<", "__lshift__"), (">>", "__rshift__")];
/// Is `self.name` assigned in this code?
fn comes_up(code: &str, me: &str, name: &str) -> bool {
    code.match_indices(&format!("{me}.{name}")).any(|(i, m)| {
        let rest = code[i + m.len()..].trim_start_matches(' ');
        !code[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_') && !code[i + m.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_') && (rest.starts_with(':') || rest.starts_with('=') && !rest.starts_with("=="))
    })
}
fn at_module_level<'t>(at: Path<'_, 't>, n: Node<'t>) -> bool { ancestor(at, n, &["function_definition", "class_definition", "lambda"]).is_none() }

/// The name of a function that `@pytest.fixture` marks, by which tests ask for it.
fn fixture<'a>(f: Node, d: Node, src: &'a str) -> Option<&'a str> {
    let own = kit::text(f.child_by_field_name("name")?, src);
    children(d).filter(|x| x.kind() == "decorator").filter_map(|x| x.named_child(0)).find_map(|x| {
        let of = if x.kind() == "call" { x.child_by_field_name("function")? } else { x };
        if kit::text(of, src).rsplit('.').next() != Some("fixture") { return None; }
        let said = x.child_by_field_name("arguments").and_then(|a| children(a).find(|k| k.kind() == "keyword_argument" && k.child_by_field_name("name").is_some_and(|n| kit::text(n, src) == "name"))).and_then(|k| k.child_by_field_name("value")).filter(|v| v.kind() == "string");
        Some(said.map_or(own, |v| kit::text(v, src).trim_matches(['"', '\''])))
    })
}
/// A parameter that pytest passes: one of a test or of a fixture.
fn is_given<'t>(at: Path<'_, 't>, n: Node<'t>, src: &str) -> bool {
    let Some(p) = at.parent(n) else { return false };
    let list = if p.kind() == "typed_parameter" { at.parent(p) } else { Some(p) };
    let Some(f) = list.filter(|l| l.kind() == "parameters").and_then(|l| at.parent(l)).filter(|f| f.kind() == "function_definition") else { return false };
    f.child_by_field_name("name").is_some_and(|x| kit::text(x, src).starts_with("test")) || at.parent(f).is_some_and(|d| d.kind() == "decorated_definition" && fixture(f, d, src).is_some())
}
fn public(name: Node, src: &str) -> bool { let t = kit::text(name, src); !t.starts_with('_') || t.ends_with("__") }
const TARGETS: &[&str] = &["identifier", "pattern_list", "tuple_pattern", "list_pattern"];

/// What a loop or a `with` at the top of a file names stays there.
fn targets<'t>(at: Path<'_, 't>, n: Node<'t>) -> Vec<Node<'t>> {
    let mut v = vec![];
    let target = n.kind() == "as_pattern_target";
    if !at_module_level(at, n) || target && ancestor(at, n, &["with_statement", "except_clause"]).is_none_or(|w| w.kind() != "with_statement") { return v; }
    let Some(left) = (if target { n.named_child(0) } else { n.child_by_field_name("left") }) else { return v };
    if left.kind() == "identifier" { v.push(left) } else if left.kind() == "tuple" || TARGETS.contains(&left.kind()) { leaves(left, &["identifier"], &mut v); }
    v
}
/// `self.size = 1`, where it first comes up: a part of the class.
fn attribute<'t>(at: Path<'_, 't>, n: Node<'t>, left: Node<'t>, src: &str) -> Option<Def<'t>> {
    let (object, name) = (left.child_by_field_name("object")?, left.child_by_field_name("attribute")?);
    let (me, word) = (kit::text(object, src), kit::text(name, src));
    if object.kind() != "identifier" || !matches!(me, "self" | "cls") { return None; }
    let class = ancestor(at, n, &["class_definition"])?;
    let (of, body) = (class.child_by_field_name("name")?, class.child_by_field_name("body")?);
    if comes_up(&src[body.start_byte()..n.start_byte()], me, word) || stated(body, word, src) { return None; }
    Some(Def::new(SymbolKind::Property, name, n, public(name, src)).owned_by(Some(kit::text(of, src).into())))
}
/// Whether a class itself defines something of this name.
fn stated(body: Node, word: &str, src: &str) -> bool {
    let is = |n: Node, kind, field| n.kind() == kind && n.child_by_field_name(field).is_some_and(|x| kit::text(x, src) == word);
    children(body).any(|s| match s.kind() {
        "expression_statement" => s.named_child(0).is_some_and(|s| is(s, "assignment", "left")),
        "decorated_definition" => s.child_by_field_name("definition").is_some_and(|d| is(d, "function_definition", "name")),
        _ => is(s, "function_definition", "name"),
    })
}
/// `HOST, PORT = load()` in a module or a class defines both.
fn assigned<'t>(at: Path<'_, 't>, n: Node<'t>, left: Node<'t>, src: &str, out: &mut Vec<Def<'t>>) {
    let class = at.parent(n).and_then(|p| at.parent(p)).and_then(|p| at.parent(p)).is_some_and(|p| p.kind() == "class_definition");
    if !(class || at_module_level(at, n)) { return; }
    let mut names = vec![left];
    while let Some(i) = names.iter().position(|x| x.kind() != "identifier") { let inner: Vec<_> = children(names[i]).filter(|x| TARGETS.contains(&x.kind())).collect(); names.splice(i..=i, inner); }
    out.extend(names.into_iter().map(|name| {
        let t = kit::text(name, src);
        let kind = if class { SymbolKind::Property } else if t.chars().any(char::is_alphabetic) && !t.chars().any(char::is_lowercase) { SymbolKind::Constant } else { SymbolKind::Variable };
        Def::new(kind, name, n, public(name, src))
    }));
}

impl Rules for PyRules {
    fn lang(&self) -> &'static str { "python" }
    fn made_by_value(&self) -> bool { true }
    fn runs_before<'t>(&self, at: kit::Path<'_, 't>, n: Node<'t>) -> bool {
        let mut n = n;
        while let Some(p) = at.parent(n) {
            if matches!(p.kind(), "function_definition" | "lambda" | "block") { return false; }
            if matches!(p.kind(), "default_parameter" | "typed_default_parameter") { return p.child_by_field_name("value") == Some(n) && at.parent(p).and_then(|l| at.parent(l)).is_some_and(|f| f.kind() == "function_definition"); }
            n = p;
        }
        false
    }
    fn types(&self) -> kit::Types {
        use kit::Pat::*;
        kit::Types {
            dialect: kit::Dialect::Python,
            holds: &[("assignment", "left", "type", "right"), ("typed_parameter", "", "type", ""), ("typed_default_parameter", "name", "type", "value"), ("default_parameter", "name", "", "value"), ("named_expression", "name", "", "value"), ("as_pattern", "alias", "", "0")],
            each: &[("for_statement", "left", "right"), ("for_in_clause", "left", "right")],
            patterns: &[("pattern_list", Row), ("tuple_pattern", Row), ("list_pattern", Row), ("as_pattern_target", Same("0"))],
            members: &[("attribute", "object", "attribute")], calls: &[("call", "function", "arguments")], elements: &[("subscript", "value")], lists: &["list", "set"], tuples: &["tuple", "expression_list"], yields: &["yield"], operators: OPERATORS, settles: &["await"],
            choices: &[("conditional_expression", "0"), ("boolean_operator", ""), ("binary_operator", "")], turns: &[("list", ""), ("sorted", ""), ("reversed", ""), ("set", ""), ("tuple", ""), ("iter", ""), ("copy.copy", ""), ("copy.deepcopy", ""), ("next", "[]"), ("max", "[]"), ("min", "[]"), ("enumerate", "enumerate")],
            functions: VOCAB.functions, result: "return_type", returns: "return_statement", literals: &["lambda"],
            same: &["parenthesized_expression", "assignment"], untold: &["Any", "object"], this: &["self", "cls"], ..Default::default()
        }
    }
    fn defs<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str, parent: Option<SymbolKind>, out: &mut Vec<Def<'t>>) {
        if !matches!(n.kind(), "function_definition" | "class_definition" | "assignment" | "augmented_assignment" | "type_alias_statement" | "for_statement" | "as_pattern_target") { return; }
        let outer = at.parent(n).filter(|p| p.kind() == "decorated_definition").unwrap_or(n);
        let def = |kind, name, outer| Def::new(kind, name, outer, public(name, src));
        let name = n.child_by_field_name("name");
        match n.kind() {
            "function_definition" => out.extend(name.map(|name| {
                let kind = if parent != Some(SymbolKind::Class) { SymbolKind::Function } else if kit::text(name, src) == "__init__" { SymbolKind::Constructor } else { SymbolKind::Method };
                def(kind, name, outer).of(Some(n))
            })),
            "class_definition" => out.extend(name.map(|name| def(SymbolKind::Class, name, outer).of(Some(n)))),
            // `type Row = dict`.
            "type_alias_statement" => out.extend(n.named_child(0).and_then(|t| t.named_child(0)).map(|t| if t.kind() == "generic_type" { t.named_child(0).unwrap_or(t) } else { t }).filter(|t| t.kind() == "identifier").map(|name| def(SymbolKind::TypeAlias, name, n))),
            "for_statement" | "as_pattern_target" => out.extend(targets(at, n).into_iter().map(|name| def(SymbolKind::Variable, name, name))),
            "assignment" => match n.child_by_field_name("left") {
                Some(l) if l.kind() == "attribute" => out.extend(attribute(at, n, l, src)),
                Some(l) if TARGETS.contains(&l.kind()) => assigned(at, n, l, src, out),
                _ => {}
            },
            _ => {}
        }
    }
    fn offers(&self, root: Node, src: &str) -> Option<Vec<String>> {
        // `__all__ = [...]`, and what is added to it later. What only running
        // it can tell leaves the rest to the names.
        let mut all: Option<Vec<String>> = None;
        for s in children(root).filter(|s| s.kind() == "expression_statement").filter_map(|s| s.named_child(0)) {
            let (list, first) = match s.kind() {
                "assignment" | "augmented_assignment" if s.child_by_field_name("left").is_some_and(|l| kit::text(l, src) == "__all__") => (s.child_by_field_name("right")?, s.kind() == "assignment"),
                "call" if s.child_by_field_name("function").is_some_and(|f| matches!(kit::text(f, src), "__all__.extend" | "__all__.append")) => (s.child_by_field_name("arguments").and_then(|a| a.named_child(0))?, false),
                _ => continue,
            };
            if !matches!(list.kind(), "list" | "tuple" | "expression_list" | "string") { return None; }
            let mut names = vec![];
            if list.kind() == "string" { names.push(list) } else { names.extend(children(list).filter(|c| !c.kind().ends_with("comment"))) }
            if names.iter().any(|c| c.kind() != "string") { return None; }
            let v = if first { all.insert(vec![]) } else { all.get_or_insert_default() };
            v.extend(names.iter().map(|c| kit::text(*c, src).trim_matches(['"', '\'']).to_string()));
        }
        all
    }
    fn imports(&self, n: Node, src: &str, out: &mut Vec<ImportFact>) {
        let t = |n: Node| squash(kit::text(n, src)).replace(' ', "");
        // `from .a import b as b` says that it passes `b` on.
        let mk = |specifier, names: Vec<ImportedName>| { let public = names.iter().any(|m| m.alias.is_empty()) || children(n).any(|c| c.kind() == "aliased_import" && c.child_by_field_name("name").map(t) == c.child_by_field_name("alias").map(t)); ImportFact { specifier, mechanism: ImportMechanism::Static, names, span: span(n), in_def: None, exported: true, public, hidden: false } };
        match n.kind() {
            "import_statement" => for c in children(n) {
                match c.kind() {
                    "dotted_name" => { let s = t(c); out.push(mk(s.clone(), vec![ImportedName { name: "*".into(), alias: s }])) }
                    "aliased_import" => if let (Some(a), Some(b)) = (c.child_by_field_name("name"), c.child_by_field_name("alias")) {
                        out.push(mk(t(a), vec![ImportedName { name: "*".into(), alias: t(b) }]))
                    },
                    _ => {}
                }
            },
            "import_from_statement" => {
                let Some(m) = n.child_by_field_name("module_name") else { return };
                let mut names = Vec::new();
                for c in children(n).filter(|c| c.id() != m.id()) {
                    match c.kind() {
                        "dotted_name" => names.push(ImportedName { name: t(c), alias: t(c) }),
                        "aliased_import" => if let (Some(a), Some(b)) = (c.child_by_field_name("name"), c.child_by_field_name("alias")) { names.push(ImportedName { name: t(a), alias: t(b) }) },
                        "wildcard_import" => names.push(ImportedName { name: "*".into(), alias: String::new() }),
                        _ => {}
                    }
                }
                out.push(mk(t(m), names));
            }
            // `a = importlib.import_module("kit.a")`.
            "assignment" => if n.child_by_field_name("left").is_some_and(|l| l.kind() == "identifier") && let Some(r) = n.child_by_field_name("right").filter(|r| r.kind() == "call")
                && r.child_by_field_name("function").is_some_and(|f| matches!(kit::text(f, src), "importlib.import_module" | "import_module"))
                && let Some(s) = r.child_by_field_name("arguments").and_then(|a| a.named_child(0)).filter(|s| s.kind() == "string") {
                let s = kit::text(s, src).trim_matches(['"', '\'']);
                if !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.')) {
                    out.push(ImportFact { specifier: s.into(), mechanism: ImportMechanism::Dynamic, names: vec![ImportedName { name: "*".into(), alias: s.into() }], span: span(n), in_def: None, exported: false, public: false, hidden: false });
                }
            },
            _ => {}
        }
    }
    fn locals<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str, out: &mut Vec<Local>) {
        // Only for the few nodes that declare something.
        let fun = || ancestor(at, n, VOCAB.functions);
        let (p, s) = match n.kind() {
            "parameters" | "lambda_parameters" => (Some(n), at.parent(n)),
            "assignment" | "augmented_assignment" => (n.child_by_field_name("left").filter(|l| matches!(l.kind(), "identifier" | "pattern_list" | "tuple_pattern" | "list_pattern")), fun()),
            "for_statement" => (n.child_by_field_name("left"), fun()),
            "named_expression" => (n.child_by_field_name("name"), fun()),
            "for_in_clause" => (n.child_by_field_name("left"), at.parent(n)),
            "as_pattern_target" => (Some(n), fun()),
            // `case Cup() as c`.
            "as_pattern" if at.parent(n).is_some_and(|p| p.kind() == "case_pattern") => (n.named_child((n.named_child_count() as u32).saturating_sub(1)).filter(|x| x.kind() == "identifier"), fun()),
            _ => return,
        };
        let (Some(p), Some(s)) = (p, s) else { return };
        let mut v = Vec::new();
        if matches!(n.kind(), "parameters" | "lambda_parameters") {
            for c in children(p) {
                if let Some(x) = if c.kind() == "identifier" { Some(c) } else { c.child_by_field_name("name").or_else(|| c.named_child(0)) }.filter(|x| x.kind() == "identifier") { v.push(x) }
            }
        } else { leaves(p, &["identifier"], &mut v); }
        out.extend(v.into_iter().map(|x| Local { name: kit::text(x, src).into(), scope: span(s) }));
    }
    fn fixture<'t>(&self, n: Node<'t>, src: &str) -> Option<(String, String)> {
        let f = Some(n).filter(|n| n.kind() == "decorated_definition")?.child_by_field_name("definition").filter(|f| f.kind() == "function_definition")?;
        Some((fixture(f, n, src)?.into(), kit::text(f.child_by_field_name("name")?, src).into()))
    }
    fn reference<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str) -> Option<Ref> {
        let p = at.parent(n)?;
        if is_given(at, n, src) { return Some(Ref { kind: RefKind::Read, qualifier: Some(GIVEN.into()) }); }
        let is = |f: &str| p.child_by_field_name(f).is_some_and(|x| x.id() == n.id());
        let callee = |x: Node| at.parent(x).is_some_and(|g| g.kind() == "call" && g.child_by_field_name("function").is_some_and(|f| f.id() == x.id()));
        // `Base` in `class A(Base[int])` is what the class extends, as in `class A(Base)`.
        let base = |x: Node<'t>| {
            let of = at.parent(x).filter(|s| s.kind() == "subscript" && s.child_by_field_name("value").is_some_and(|v| v.id() == x.id())).unwrap_or(x);
            at.parent(of).is_some_and(|l| l.kind() == "argument_list" && at.parent(l).is_some_and(|g| g.kind() == "class_definition"))
        };
        if p.kind() == "attribute" && is("attribute") {
            let o = kit::text(p.child_by_field_name("object")?, src);
            let q = if o.len() <= 80 && o.chars().all(|c| c.is_alphanumeric() || "_.".contains(c)) { o.to_string() } else { "?".into() };
            let write = at.parent(p).is_some_and(|a| a.kind() == "assignment" && a.child_by_field_name("left") == Some(p));
            return Some(Ref { kind: if base(p) { RefKind::Extends } else if callee(p) { RefKind::Call } else if write { RefKind::Write } else { RefKind::Read }, qualifier: Some(q) });
        }
        if p.kind() == "keyword_argument" && is("name") { return None; }
        if base(n) { return Some(Ref { kind: RefKind::Extends, qualifier: None }); }
        if ancestor(at, n, &["type"]).is_some() { return Some(Ref { kind: RefKind::Type, qualifier: None }); }
        Some(Ref { kind: if callee(n) { RefKind::Call } else { RefKind::Read }, qualifier: None })
    }
    fn lifts<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str, out: &mut Vec<Local>) {
        if n.kind() != "global_statement" { return; }
        let Some(f) = ancestor(at, n, VOCAB.functions) else { return };
        out.extend(children(n).filter(|c| c.kind() == "identifier").map(|c| Local { name: kit::text(c, src).into(), scope: span(f) }));
    }
    /// `def f(x: List['Cart'])` names a type that is defined further down.
    fn spelled<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str, out: &mut Vec<(Span, Ref)>) {
        if n.kind() != "string" { return; }
        let (Some(text), None) = (children(n).find(|c| c.kind() == "string_content"), children(n).find(|c| c.kind() == "interpolation")) else { return };
        let word = |n: Option<Node<'t>>| n.map_or("", |n| kit::text(n, src).rsplit('.').next().unwrap_or(""));
        let (mut c, mut typed, mut first) = (n, false, false);
        while let Some(p) = at.parent(c) {
            match p.kind() {
                "type" => typed = true,
                "generic_type" | "subscript" => {
                    let of = word(p.named_child(0));
                    // What these hold are words, not types.
                    if of == "Literal" || of == "Annotated" && !first && p.named_child(1).is_some_and(|x| x.id() != c.id() || p.kind() == "generic_type") { return; }
                    if p.kind() == "subscript" && !typed && !TYPING.contains(&of) { return; }
                    typed = true;
                }
                "type_parameter" => first = p.named_child(0).is_some_and(|x| x.id() == c.id()),
                "binary_operator" | "tuple" | "list" | "parenthesized_expression" => {}
                // `usefixtures("client")`.
                "argument_list" if matches!(word(at.parent(p).and_then(|c| c.child_by_field_name("function"))), "usefixtures" | "getfixturevalue") => { out.push((span(text), Ref { kind: RefKind::Read, qualifier: Some(GIVEN.into()) })); return; }
                "argument_list" => { typed |= word(at.parent(p).and_then(|c| c.child_by_field_name("function"))) == "cast" && p.named_child(0).is_some_and(|f| f.id() == c.id()); break; }
                "keyword_argument" => { typed |= word(p.child_by_field_name("name")) == "bound"; break; }
                "assignment" => { typed |= word(p.child_by_field_name("type")) == "TypeAlias"; break; }
                _ => break,
            }
            c = p;
        }
        if !typed { return; }
        let (start, s) = (text.start_byte(), kit::text(text, src));
        let part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.');
        let mut at = 0;
        while let Some(a) = s[at..].find(part).map(|i| at + i) {
            let end = s[a..].find(|c| !part(c)).map_or(s.len(), |i| a + i);
            let (of, name) = s[a..end].rsplit_once('.').map_or((None, &s[a..end]), |(q, n)| (Some(q.to_string()), n));
            if name.starts_with(|c: char| c.is_alphabetic() || c == '_') && !matches!(name, "None" | "True" | "False") { out.push((Span::new(start + end - name.len(), start + end), Ref { kind: RefKind::Type, qualifier: of })); }
            at = end;
        }
    }
    fn docstring<'t>(&self, b: Node<'t>) -> Option<Node<'t>> {
        let first = children(b).find(|c| c.kind() != "comment")?;
        if first.kind() == "string" { return Some(first); }
        (first.kind() == "expression_statement").then(|| first.named_child(0)).flatten().filter(|s| s.kind() == "string")
    }
}

/// Names of `typing` that take types in brackets.
const TYPING: [&str; 26] = ["Type", "type", "Union", "Optional", "List", "list", "Dict", "dict", "Tuple", "tuple", "Set", "set", "FrozenSet", "Callable", "Sequence", "Iterable", "Iterator", "Generator", "Mapping", "Awaitable", "Coroutine", "AsyncIterator", "AsyncGenerator", "ClassVar", "Annotated", "Final"];

/// Does the file of a package give something this name? Then it hides a module
/// in the package.
fn defines(p: &dyn ProjectView, init: &str, name: &str) -> bool {
    let package = init.trim_end_matches("/__init__.py").rsplit('/').next().unwrap_or("");
    p.imports(init).iter().any(|i| i.names.iter().any(|n| n.alias == name && !(n.name == name && matches!(i.specifier.rsplit('.').next(), Some(last) if last.is_empty() || last == package))))
        || p.read(init).is_some_and(|s| s.lines().any(|l| match ["def ", "class ", "async def "].iter().find_map(|w| l.strip_prefix(w)) {
            Some(r) => r.strip_prefix(name).is_some_and(|r| r.starts_with(['(', ':', '['])),
            None => l.strip_prefix(name).map(str::trim_start).is_some_and(|r| r.starts_with('=') && !r.starts_with("==") || r.starts_with(':') && l.contains('=')),
        }))
}
struct PyResolver { roots: Vec<String> }
impl PyResolver {
    fn module(&self, p: &dyn ProjectView, dir: &str, dotted: &str) -> Option<String> {
        let base = join(dir, &dotted.replace('.', "/"))?;
        [format!("{base}.py"), format!("{base}/__init__.py"), format!("{base}.pyi")].into_iter().find(|f| p.exists(f))
            .or_else(|| (base.is_empty()).then(|| "__init__.py".to_string()).filter(|f| p.exists(f)))
    }
}
impl ImportResolver for PyResolver {
    fn fixtures(&self, path: &str) -> Vec<String> { std::iter::successors(Some(dir_of(path)), |d| (!d.is_empty()).then(|| dir_of(d))).map(|d| if d.is_empty() { "conftest.py".into() } else { format!("{d}/conftest.py") }).filter(|c| c != path).collect() }
    fn within(&self, outer: &str, inner: &str) -> bool { outer == inner }
    fn names_file(&self, from: &str, specifier: &str, name: &str, path: &str) -> bool {
        let file = path.trim_end_matches(".pyi").trim_end_matches(".py");
        let file = file.strip_suffix("/__init__").unwrap_or(file);
        let rest = specifier.trim_start_matches('.');
        let dots = specifier.len() - rest.len();
        let want = if rest.is_empty() { name.to_string() } else { format!("{}/{name}", rest.replace('.', "/")) };
        let Some(before) = file.strip_suffix(want.as_str()) else { return false };
        if dots == 0 { return before.is_empty() || before.ends_with('/'); }
        let up = (1..dots).fold(dir_of(from), |d, _| dir_of(d));
        before.trim_end_matches('/') == up
    }
    fn resolve(&self, from: &str, i: &ImportFact, p: &dyn ProjectView) -> Vec<ImportTarget> {
        let dots = i.specifier.chars().take_while(|c| *c == '.').count();
        let rest = &i.specifier[dots..];
        let find = |dotted: &str| -> Option<String> {
            if dots > 0 {
                let mut d = dir_of(from);
                for _ in 1..dots { d = dir_of(d); }
                if dotted.is_empty() { return Some(if d.is_empty() { "__init__.py".into() } else { format!("{d}/__init__.py") }).filter(|f| p.exists(f)); }
                return self.module(p, d, dotted);
            }
            // A script, or a test, sees what is beside it, unless that is a
            // package. `import json` is meant for the standard library.
            self.roots.iter().find_map(|r| self.module(p, r, dotted)).or_else(|| {
                let own = dir_of(from);
                (!dotted.is_empty() && !own.is_empty() && !STANDARD.lines().any(|m| Some(m) == dotted.split('.').next()) && !p.exists(&format!("{own}/__init__.py"))).then(|| self.module(p, own, dotted)).flatten()
            })
        };
        let mut out: Vec<ImportTarget> = find(rest).map(ImportTarget::File).into_iter().collect();
        // `from pkg import mod`: the name may be a submodule.
        for n in i.names.iter().filter(|n| n.name != "*") {
            let d = if rest.is_empty() { n.name.clone() } else { format!("{rest}.{}", n.name) };
            // What the package itself calls so comes first.
            if let Some(ImportTarget::File(init)) = out.first() && init.ends_with("__init__.py") && defines(p, init, &n.name) { continue; }
            if let Some(f) = find(&d).map(ImportTarget::File) && !out.contains(&f) { out.push(f); }
        }
        if out.is_empty() && dots == 0 {
            out.push(ImportTarget::Package { manager: "pypi".into(), name: rest.split('.').next().unwrap_or(rest).into() });
        }
        out
    }
}
