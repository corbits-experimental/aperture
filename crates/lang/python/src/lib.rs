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
    fn version(&self) -> u32 { 7 }
    fn extension(&self, name: &str) -> Option<&'static str> { matches!(name, "python" | "py").then_some("py") }
    fn matches(&self, path: &str) -> bool { path.ends_with(".py") || path.ends_with(".pyi") }
    fn parse(&self, _: &str, src: &str) -> Option<Tree> { kit::parse(&tree_sitter_python::LANGUAGE.into(), src) }
    fn extract(&self, path: &str, src: &str, tree: &Tree, limits: &Limits) -> FileFacts { kit::extract(&PyRules, path, src, tree, limits) }
    fn naming(&self) -> Naming { Naming { hidden: Some('_'), ..Default::default() } }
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
fn at_module_level<'t>(at: Path<'_, 't>, n: Node<'t>) -> bool { ancestor(at, n, &["function_definition", "class_definition", "lambda"]).is_none() }

impl Rules for PyRules {
    fn lang(&self) -> &'static str { "python" }
    fn types(&self) -> kit::Types {
        use kit::Pat::*;
        kit::Types {
            dialect: kit::Dialect::Python,
            holds: &[("assignment", "left", "type", "right"), ("typed_parameter", "", "type", ""), ("typed_default_parameter", "name", "type", "value"), ("default_parameter", "name", "", "value"), ("named_expression", "name", "", "value"), ("as_pattern", "alias", "", "0")],
            each: &[("for_statement", "left", "right"), ("for_in_clause", "left", "right")],
            patterns: &[("pattern_list", Row), ("tuple_pattern", Row), ("list_pattern", Row), ("as_pattern_target", Same("0"))],
            members: &[("attribute", "object", "attribute")], calls: &[("call", "function", "arguments")], elements: &[("subscript", "value")], lists: &["list", "set"], settles: &["await"],
            choices: &[("conditional_expression", "0"), ("boolean_operator", "")], turns: &[("list", ""), ("sorted", ""), ("reversed", ""), ("set", ""), ("tuple", ""), ("iter", ""), ("copy.copy", ""), ("copy.deepcopy", ""), ("next", "[]"), ("max", "[]"), ("min", "[]"), ("enumerate", "enumerate")],
            functions: VOCAB.functions, result: "return_type", returns: "return_statement", literals: &["lambda"],
            same: &["parenthesized_expression", "assignment"], untold: &["Any", "object"], this: &["self", "cls"], ..Default::default()
        }
    }
    fn defs<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str, parent: Option<SymbolKind>, out: &mut Vec<Def<'t>>) {
        if !matches!(n.kind(), "function_definition" | "class_definition" | "assignment" | "type_alias_statement") { return; }
        let outer = at.parent(n).filter(|p| p.kind() == "decorated_definition").unwrap_or(n);
        let public = |x: Node| { let t = kit::text(x, src); !t.starts_with('_') || t.ends_with("__") };
        match n.kind() {
            "function_definition" => if let Some(name) = n.child_by_field_name("name") {
                let kind = if parent == Some(SymbolKind::Class) { if kit::text(name, src) == "__init__" { SymbolKind::Constructor } else { SymbolKind::Method } } else { SymbolKind::Function };
                out.push(Def { kind, name, name_text: None, owner: None, outer, params: n.child_by_field_name("parameters"), body: n.child_by_field_name("body"), exported: public(name) });
            },
            "class_definition" => if let Some(name) = n.child_by_field_name("name") {
                out.push(Def { kind: SymbolKind::Class, name, name_text: None, owner: None, outer, params: None, body: n.child_by_field_name("body"), exported: public(name) });
            },
            "assignment" => if let Some(left) = n.child_by_field_name("left").filter(|l| matches!(l.kind(), "identifier" | "pattern_list" | "tuple_pattern" | "list_pattern")) {
                let class = at.parent(n).and_then(|p| at.parent(p)).and_then(|p| at.parent(p)).is_some_and(|p| p.kind() == "class_definition");
                if !(at_module_level(at, n) || class) { return; }
                // `HOST, PORT = load()` defines both.
                let mut names = vec![left];
                while let Some(i) = names.iter().position(|x| x.kind() != "identifier") { let inner: Vec<_> = children(names[i]).filter(|x| matches!(x.kind(), "identifier" | "pattern_list" | "tuple_pattern" | "list_pattern")).collect(); names.splice(i..=i, inner); }
                for name in names {
                    let t = kit::text(name, src);
                    let kind = if class { SymbolKind::Property } else if t.chars().any(char::is_alphabetic) && !t.chars().any(char::is_lowercase) { SymbolKind::Constant } else { SymbolKind::Variable };
                    out.push(Def { kind, name, name_text: None, owner: None, outer: n, params: None, body: None, exported: public(name) });
                }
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
    fn reference<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str) -> Option<Ref> {
        let p = at.parent(n)?;
        let is = |f: &str| p.child_by_field_name(f).is_some_and(|x| x.id() == n.id());
        let callee = |x: Node| at.parent(x).is_some_and(|g| g.kind() == "call" && g.child_by_field_name("function").is_some_and(|f| f.id() == x.id()));
        if p.kind() == "attribute" && is("attribute") {
            let o = kit::text(p.child_by_field_name("object")?, src);
            let q = if o.len() <= 80 && o.chars().all(|c| c.is_alphanumeric() || "_.".contains(c)) { o.to_string() } else { "?".into() };
            let base = at.parent(p).is_some_and(|l| l.kind() == "argument_list" && at.parent(l).is_some_and(|g| g.kind() == "class_definition"));
            return Some(Ref { kind: if base { RefKind::Extends } else if callee(p) { RefKind::Call } else { RefKind::Read }, qualifier: Some(q) });
        }
        if p.kind() == "keyword_argument" && is("name") { return None; }
        if p.kind() == "argument_list" && at.parent(p).is_some_and(|g| g.kind() == "class_definition") { return Some(Ref { kind: RefKind::Extends, qualifier: None }); }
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

struct PyResolver { roots: Vec<String> }
impl PyResolver {
    fn module(&self, p: &dyn ProjectView, dir: &str, dotted: &str) -> Option<String> {
        let base = join(dir, &dotted.replace('.', "/"))?;
        [format!("{base}.py"), format!("{base}/__init__.py"), format!("{base}.pyi")].into_iter().find(|f| p.exists(f))
            .or_else(|| (base.is_empty()).then(|| "__init__.py".to_string()).filter(|f| p.exists(f)))
    }
}
impl ImportResolver for PyResolver {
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
            self.roots.iter().find_map(|r| self.module(p, r, dotted))
        };
        let mut out: Vec<ImportTarget> = find(rest).map(ImportTarget::File).into_iter().collect();
        // `from pkg import mod`: the name may be a submodule.
        for n in i.names.iter().filter(|n| n.name != "*") {
            let d = if rest.is_empty() { n.name.clone() } else { format!("{rest}.{}", n.name) };
            if let Some(f) = find(&d).map(ImportTarget::File) && !out.contains(&f) { out.push(f); }
        }
        if out.is_empty() && dots == 0 {
            out.push(ImportTarget::Package { manager: "pypi".into(), name: rest.split('.').next().unwrap_or(rest).into() });
        }
        out
    }
}
