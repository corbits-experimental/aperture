//! Go: extraction and package resolution.

mod flow;

use aperture_model::*;
use aperture_module_api::tree_sitter::{Node, Tree};
use aperture_module_api::*;
use aperture_syntax_kit::{self as kit, *};

pub struct Go;
struct GoRules;
impl LanguageModule for Go {
    fn id(&self) -> &'static str { "go" }
    fn version(&self) -> u32 { 11 }
    fn extension(&self, name: &str) -> Option<&'static str> { (name == "go").then_some("go") }
    fn is_test_file(&self, name: &str) -> bool { name.ends_with("_test.go") }
    fn extensions(&self) -> &'static [&'static str] { &["go"] }
    fn config_files(&self) -> &[&'static str] { &["go.mod"] }
    fn parse(&self, _: &str, src: &str) -> Option<Tree> { kit::parse(&tree_sitter_go::LANGUAGE.into(), src) }
    fn extract(&self, path: &str, src: &str, tree: &Tree, limits: &Limits) -> FileFacts { kit::extract(&GoRules, path, src, tree, limits) }
    fn packages(&self, p: &dyn ProjectView) -> Vec<Package> {
        let mut out: Vec<Package> = p.paths().iter().filter(|f| f.as_str() == "go.mod" || f.ends_with("/go.mod")).filter_map(|f| {
            let name = p.read(f)?.lines().find_map(|l| Some(l.trim().strip_prefix("module")?.split_whitespace().next()?.trim_matches('"').to_string()))?;
            Some(Package { dir: dir_of(f).into(), name, language: "go", entries: Some(vec![]), private: false })
        }).collect();
        for f in p.paths().iter().filter(|f| f.ends_with(".go") && !f.ends_with("_test.go")) {
            let dir = dir_of(f);
            // Only the module and what stands below `internal/`'s parent may
            // name what is in it.
            if dir.split('/').any(|x| matches!(x, "internal" | "testdata" | "vendor") || x.starts_with(['_', '.'])) { continue; }
            let Some(m) = out.iter_mut().filter(|m| inside(dir, &m.dir)).max_by_key(|m| m.dir.len()) else { continue };
            // A program can stand beside a package, left out of the usual build.
            if p.read(f).is_some_and(|s| s.lines().find_map(|l| l.strip_prefix("package ")).is_some_and(|n| n.split_whitespace().next() == Some("main"))) { continue; }
            let name = dir[m.dir.len()..].trim_start_matches('/').to_string();
            m.entries.get_or_insert_default().push(Entry { name, file: f.clone(), all_imports: false });
        }
        out
    }
    fn resolver(&self, p: &dyn ProjectView) -> std::sync::Arc<dyn ImportResolver> {
        let mut mods: Vec<(String, String)> = p.paths().iter().filter(|f| *f == "go.mod" || f.ends_with("/go.mod")).filter_map(|f| {
            let t = p.read(f)?;
            let m = t.lines().find_map(|l| l.trim().strip_prefix("module "))?.trim().trim_matches('"').to_string();
            // The standard library's own module; its packages carry no prefix.
            Some((if m == "std" { String::new() } else { m }, dir_of(f).to_string()))
        }).collect();
        mods.sort_by_key(|m| std::cmp::Reverse(m.0.len()));
        std::sync::Arc::new(GoResolver { mods })
    }
    fn tokens(&self, path: &str, src: &str) -> Vec<(Span, u64)> { self.parse(path, src).map(|t| kit::tokens(&GoRules, src, &t)).unwrap_or_default() }
    fn frames(&self) -> &'static [(&'static str, &'static str)] { &[("package p\n", ""), ("package p\nfunc _() {\n", "\n}"), ("package p\nvar _ = ", ""), ("package p\ntype _ struct {\n", "\n}")] }
    fn semantics(&self) -> &'static Semantics { &SEMANTICS }
    fn vocabulary(&self) -> &'static Vocabulary { &VOCAB }
    fn library(&self) -> &'static str { include_str!("library.txt") }
}
static SEMANTICS: Semantics = Semantics { spellings: &[("interface{}", "any")], settings: &["mod", "work"], shared: true, subtyping: Subtyping::MethodSets, ancestors: Ancestors::Near, keys_are_values: true, test_names: &["Test", "Benchmark", "Example", "Fuzz"], called_from_outside: &["//go:linkname ", "//export "], data_dirs: &["testdata"], ..Semantics::DEFAULT };
static VOCAB: Vocabulary = Vocabulary {
    functions: &["function_declaration", "method_declaration", "func_literal"],
    branches: &["if_statement", "for_statement", "expression_case", "type_case", "communication_case"],
    nesting: &["if_statement", "for_statement", "expression_switch_statement", "type_switch_statement", "select_statement", "func_literal"],
    loops: &["for_statement"],
    binary: &["binary_expression"],
    short_circuit: &["&&", "||"],
    calls: &["call_expression"],
    allocations: &[("call_expression", "make("), ("call_expression", "new("), ("call_expression", "append("), ("composite_literal", ""), ("func_literal", ""), ("call_expression", "fmt.Sprintf")],
    parameters: &["parameter_declaration", "variadic_parameter_declaration"],
    optional: &["variadic_parameter_declaration"],
    by_name: (&[], &[]),
    flow: &flow::FLOW,
    models: include_str!("models.txt"),
    implicit: &["String", "Error", "Unwrap", "Is", "As", "ServeHTTP", "MarshalJSON", "UnmarshalJSON", "MarshalText", "UnmarshalText", "MarshalYAML", "UnmarshalYAML", "Read", "Write", "Close", "Seek", "ReadFrom", "WriteTo", "ReadAt", "WriteAt", "Len", "Less", "Swap", "Push", "Pop", "Scan", "Value", "Format", "GoString", "RoundTrip", "Lock", "Unlock", "Deadline", "Done", "Err"],
    inert: &[],
};
fn children_have(n: Node, kind: &str) -> bool { (0..n.child_count()).filter_map(|i| n.child(i)).any(|c| c.kind() == kind) }
fn upper(n: Node, src: &str) -> bool { kit::text(n, src).starts_with(char::is_uppercase) }

impl Rules for GoRules {
    fn lang(&self) -> &'static str { "go" }
    fn types(&self) -> kit::Types {
        kit::Types {
            dialect: kit::Dialect::Go,
            holds: &[("short_var_declaration", "left", "", "right"), ("var_spec", "name", "type", "value"), ("const_spec", "name", "type", "value"), ("parameter_declaration", "name", "type", ""), ("field_declaration", "name", "type", ""), ("assignment_statement", "left", "", "right"), ("receive_statement", "left", "", "right")],
            each: &[("range_clause", "left", "right")],
            makes: &[("composite_literal", "type"), ("type_assertion_expression", "type"), ("type_conversion_expression", "type")], members: &[("selector_expression", "operand", "field")], calls: &[("call_expression", "function", "arguments")],
            elements: &[("index_expression", "operand")], choices: &[("slice_expression", "operand")], aliases: &[("type_spec", "type"), ("type_alias", "type")], generics: &["type_parameter_list"], literals: &["func_literal"],
            cases: &[("type_case", "type_switch_statement", "alias", "type")], given_types: &["new", "make"], turns: &[("append", ""), ("slices.Clone", ""), ("maps.Clone", ""), ("bytes.Clone", "")],
            functions: &["function_declaration", "method_declaration", "func_literal", "method_elem", "method_spec"], result: "result", returns: "return_statement", same: &["parenthesized_expression", "unary_expression"], ..Default::default()
        }
    }
    // Go also calls closures and struct values literals; those hold code.
    fn is_literal(&self, k: &str) -> bool {
        matches!(k, "int_literal" | "float_literal" | "imaginary_literal" | "rune_literal" | "true" | "false" | "nil") || k.contains("string_literal")
    }
    fn takes_over(&self, d: &Def) -> usize {
        d.body.map_or(0, |b| match b.kind() {
            "interface_type" => children(b).filter(|c| c.kind() == "type_elem").count(),
            // An embedded field has a type and no name.
            "struct_type" => children(b).filter(|c| c.kind() == "field_declaration_list").flat_map(children).filter(|c| c.kind() == "field_declaration" && c.child_by_field_name("name").is_none()).count(),
            _ => 0,
        })
    }
    fn defs<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str, parent: Option<SymbolKind>, out: &mut Vec<Def<'t>>) {
        let f = |x: &str| n.child_by_field_name(x);
        if !matches!(n.kind(), "function_declaration" | "method_declaration" | "type_spec" | "type_alias" | "const_spec" | "var_spec" | "field_declaration" | "method_elem" | "method_spec") { return; }
        let top = at.parent(n).is_some_and(|p| at.parent(p).is_some_and(|g| g.kind() == "source_file") || at.parent(p).and_then(|g| at.parent(g)).is_some_and(|g| g.kind() == "source_file"));
        let decl = |n: Node<'t>| at.parent(n).filter(|p| p.named_child_count() == 1 && p.kind().ends_with("_declaration")).unwrap_or(n);
        let mut push = |kind, name: Node<'t>, owner, outer, params, body| out.push(Def { kind, exported: upper(name, src), name, name_text: None, owner, outer, params, body });
        match n.kind() {
            "function_declaration" => if let Some(x) = f("name") { push(SymbolKind::Function, x, None, n, f("parameters"), f("body")) },
            "method_declaration" => if let Some(x) = f("name") {
                let mut v = Vec::new();
                if let Some(r) = f("receiver") { leaves(r, &["type_identifier"], &mut v); }
                push(SymbolKind::Method, x, v.iter().min_by_key(|t| t.start_byte()).map(|t| kit::text(*t, src).to_string()), n, f("parameters"), f("body"))
            },
            "type_spec" => if let Some(x) = f("name") {
                let t = f("type");
                let kind = match t.map(|t| t.kind()) { Some("struct_type") => SymbolKind::Struct, Some("interface_type") => SymbolKind::Interface, _ => SymbolKind::TypeAlias };
                push(kind, x, None, decl(n), None, t.filter(|_| kind != SymbolKind::TypeAlias))
            },
            "type_alias" => if let Some(x) = f("name") { push(SymbolKind::TypeAlias, x, None, decl(n), None, None) },
            "field_declaration" if parent == Some(SymbolKind::Struct) || matches!(parent, Some(SymbolKind::Variable | SymbolKind::Constant)) && ancestor(at, n, VOCAB.functions).is_none() => {
                for x in children(n).filter(|c| c.kind() == "field_identifier") { push(SymbolKind::Field, x, None, n, None, None) }
                // An embedded type is a field of the same name.
                if let Some(x) = f("type").filter(|_| f("name").is_none()).and_then(type_name) { push(SymbolKind::Field, x, None, n, None, None) }
            },
            "method_elem" | "method_spec" => if let Some(x) = f("name") { push(SymbolKind::Method, x, None, n, f("parameters"), None) },
            "const_spec" | "var_spec" if top || parent.is_none() && ancestor(at, n, VOCAB.functions).is_none() => {
                let k = if n.kind() == "const_spec" { SymbolKind::Constant } else { SymbolKind::Variable };
                for x in children(n).filter(|c| c.kind() == "identifier" && f("value").is_none_or(|v| c.start_byte() < v.start_byte())) { push(k, x, None, n, None, None) }
            }
            _ => {}
        }
    }
    fn imports(&self, n: Node, src: &str, out: &mut Vec<ImportFact>) {
        if n.kind() != "import_spec" { return; }
        let Some(p) = n.child_by_field_name("path") else { return };
        let s = kit::text(p, src).trim_matches(['"', '`']).to_string();
        let mut last = s.rsplit('/').next().unwrap_or(&s);
        if last.starts_with('v') && last[1..].parse::<u32>().is_ok() { last = s.rsplit('/').nth(1).unwrap_or(last); }
        let alias = n.child_by_field_name("name").map(|x| kit::text(x, src).to_string()).unwrap_or_else(|| last.trim_start_matches("go-").to_string());
        // What the package calls itself can differ: see `PACKAGE`.
        let names = match alias.as_str() { "_" => vec![], "." => vec![ImportedName { name: "*".into(), alias: String::new() }], _ => vec![ImportedName { name: "*".into(), alias }] };
        out.push(ImportFact { specifier: s, mechanism: ImportMechanism::Static, names, span: span(n), in_def: None, exported: false, public: false, hidden: false });
    }
    fn locals<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str, out: &mut Vec<Local>) {
        let block = || ancestor(at, n, &["block", "if_statement", "for_statement", "expression_switch_statement", "type_switch_statement", "expression_case", "communication_case"]);
        let after = |s: Node| Span::new(n.end_byte(), s.end_byte());
        let mut v = Vec::new();
        let scope = match n.kind() {
            "parameter_declaration" | "variadic_parameter_declaration" => {
                v.extend(children(n).filter(|c| c.kind() == "identifier"));
                ancestor(at, n, VOCAB.functions).map(span)
            }
            "short_var_declaration" | "range_clause" | "receive_statement" => { if let Some(l) = n.child_by_field_name("left") { leaves(l, &["identifier"], &mut v); } block().map(after) }
            "var_spec" | "const_spec" if ancestor(at, n, VOCAB.functions).is_some() => { v.extend(children(n).filter(|c| c.kind() == "identifier")); block().map(after) }
            "type_case" | "default_case" => { if let Some(l) = at.parent(n).filter(|p| p.kind() == "type_switch_statement").and_then(|p| p.child_by_field_name("alias")) { leaves(l, &["identifier"], &mut v); } Some(span(n)) }
            "type_parameter_declaration" => { v.extend(children(n).filter(|c| c.kind() == "identifier")); at.parent(n).and_then(|p| at.parent(p)).map(span) }
            _ => return,
        };
        if let Some(s) = scope { out.extend(v.into_iter().map(|x| Local { name: kit::text(x, src).into(), scope: s })); }
    }
    fn is_use<'t>(&self, at: Path<'_, 't>, n: Node<'t>) -> bool { n.kind() == "type_identifier" && embedded(at, n) }
    fn reference<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str) -> Option<Ref> {
        let p = at.parent(n)?;
        match (n.kind(), p.kind()) {
            // `size := size()`: the first one is new.
            ("identifier", "expression_list") if at.parent(p).is_some_and(|d| matches!(d.kind(), "short_var_declaration" | "range_clause" | "receive_statement") && d.child_by_field_name("left") == Some(p) && children_have(d, ":=")) => None,
            ("package_identifier", _) | (_, "package_clause") => None,
            ("identifier", "literal_element") if at.parent(p).is_some_and(|k| k.kind() == "keyed_element" && k.named_child(0) == Some(p)) => key(at, p, src),
            ("field_identifier", "selector_expression") => {
                let o = kit::text(p.child_by_field_name("operand")?, src);
                let q = if o.len() <= 80 && o.chars().all(|c| c.is_alphanumeric() || "_.".contains(c)) { o.to_string() } else { "?".into() };
                Some(Ref { kind: if is_called(at, p, src) { RefKind::Call } else { RefKind::Read }, qualifier: Some(q) })
            }
            ("field_identifier", _) => None,
            ("type_identifier", "qualified_type") if converts(at, p) => Some(Ref { kind: RefKind::Call, qualifier: p.child_by_field_name("package").map(|x| kit::text(x, src).to_string()) }),
            ("type_identifier", _) if converts(at, n) => Some(Ref { kind: RefKind::Call, qualifier: None }),
            ("type_identifier", "qualified_type") => Some(Ref { kind: if embedded(at, n) { RefKind::Extends } else { RefKind::Type }, qualifier: p.child_by_field_name("package").map(|x| kit::text(x, src).to_string()) }),
            ("type_identifier", _) => Some(Ref { kind: if embedded(at, n) { RefKind::Extends } else { RefKind::Type }, qualifier: None }),
            _ => Some(Ref { kind: if is_called(at, n, src) { RefKind::Call } else { RefKind::Read }, qualifier: None }),
        }
    }
}
/// Whether this is what a call calls. Also `New[string](3)`; in `all[i](3)` it
/// is an element that is called.
fn is_called<'t>(at: Path<'_, 't>, n: Node<'t>, src: &str) -> bool {
    let called = |x: Node<'t>| at.parent(x).is_some_and(|g| g.kind() == "call_expression" && g.child_by_field_name("function").is_some_and(|f| f.id() == x.id()));
    called(n) || at.parent(n).is_some_and(|g| called(g) && match g.kind() {
        "type_instantiation_expression" => g.named_child(0) == Some(n),
        "index_expression" => g.child_by_field_name("operand") == Some(n) && g.child_by_field_name("index").is_some_and(|i| type_argument(i, src)),
        _ => false,
    })
}
/// The grammar takes `New[string](3)` for a conversion, too.
fn converts<'t>(at: Path<'_, 't>, n: Node<'t>) -> bool {
    at.parent(n).is_some_and(|g| g.kind() == "generic_type" && g.child_by_field_name("type") == Some(n) && at.parent(g).is_some_and(|c| c.kind() == "type_conversion_expression" && c.child_by_field_name("type") == Some(g)))
}
/// The key `p` in what is written out: `Store{db: x}` has a field there,
/// `map[string]int{key: 1}` a value.
fn key<'t>(at: Path<'_, 't>, p: Node<'t>, src: &str) -> Option<Ref> {
    let of = literal_type(at, p, src)?;
    // `struct{ id int }{id: 1}`, written out right here.
    if of.starts_with("struct") && of.trim_start_matches("struct").trim_start().starts_with('{') { return Some(Ref { kind: RefKind::Read, qualifier: Some(format!(": {of}")) }); }
    Some(Ref { kind: RefKind::Read, qualifier: (!of.starts_with("map[") && !of.starts_with('[')).then(|| format!(":{}", of.split(['[', '{']).next().unwrap_or("").replace('.', "/"))) })
}
/// Whether what stands in `[ ]` before a call is a type, which the grammar
/// does not tell: `string`, `db.Row` or `Row`, but not `i` or `len(x) - 1`.
fn type_argument(n: Node, src: &str) -> bool {
    const BASIC: &[&str] = &["any", "bool", "byte", "comparable", "error", "float32", "float64", "int", "int8", "int16", "int32", "int64", "rune", "string", "uint", "uint8", "uint16", "uint32", "uint64", "uintptr", "complex64", "complex128"];
    match n.kind() {
        "identifier" => { let t = kit::text(n, src); BASIC.contains(&t) || t.starts_with(char::is_uppercase) || t.len() > 2 && t.ends_with("Type") }
        "selector_expression" => n.child_by_field_name("field").is_some_and(|f| kit::text(f, src).starts_with(char::is_uppercase)),
        k => k.ends_with("_type") || k == "unary_expression" && kit::text(n, src).starts_with('*'),
    }
}
/// The name in `Store`, `*db.Store` and `Store[T]`.
fn type_name(n: Node) -> Option<Node> {
    match n.kind() {
        "type_identifier" => Some(n),
        "qualified_type" => n.child_by_field_name("name"),
        "generic_type" => type_name(n.child_by_field_name("type")?),
        _ => None,
    }
}
/// Whether a type stands here for all that it has: in a struct without a name
/// for it, or in an interface.
fn embedded<'t>(at: Path<'_, 't>, n: Node<'t>) -> bool {
    let (mut c, mut p) = (n, at.parent(n));
    while let Some(x) = p {
        match x.kind() {
            "qualified_type" => {}
            "generic_type" if x.child_by_field_name("type") == Some(c) => {}
            "type_elem" if x.named_child_count() == 1 => return at.parent(x).is_some_and(|i| i.kind() == "interface_type"),
            "field_declaration" => return x.child_by_field_name("name").is_none(),
            _ => return false,
        }
        (c, p) = (x, at.parent(x));
    }
    false
}
/// The type of the object that a key is written in, also where only the list
/// around says it.
fn literal_type<'t>(at: Path<'_, 't>, n: Node<'t>, src: &str) -> Option<String> {
    let (mut c, mut p, mut deep) = (n, at.parent(n), 0);
    while let Some(x) = p {
        match x.kind() {
            "literal_value" => deep += 1,
            "literal_element" | "keyed_element" => {}
            "composite_literal" => {
                let mut t = kit::text(x.child_by_field_name("type").filter(|t| *t != c)?, src).trim();
                for _ in 1..deep {
                    let i = t.strip_prefix("map").unwrap_or(t);
                    let mut open = 0;
                    let end = i.find(|c| { match c { '[' => open += 1, ']' => open -= 1, _ => {} } open == 0 })?;
                    t = i[end + 1..].trim_start_matches(['*', ' ']);
                }
                return Some(t.to_string());
            }
            _ => return None,
        }
        (c, p) = (x, at.parent(x));
    }
    None
}
struct GoResolver { mods: Vec<(String, String)> }
fn package_files(p: &dyn ProjectView, dir: &str) -> Vec<String> {
    let pre = if dir.is_empty() { String::new() } else { format!("{dir}/") };
    let all = p.paths();
    let from = all.partition_point(|x| x.as_str() < pre.as_str());
    all[from..].iter().take_while(|x| x.starts_with(&pre)).filter(|x| x.ends_with(".go") && !x[pre.len()..].contains('/')).cloned().collect()
}
impl ImportResolver for GoResolver {
    fn resolve(&self, from: &str, i: &ImportFact, p: &dyn ProjectView) -> Vec<ImportTarget> {
        let package = |d: &str| -> Vec<_> { package_files(p, d).into_iter().filter(|f| !f.ends_with("_test.go")).map(ImportTarget::File).collect() };
        // A vendored copy wins over anything else, nearest first.
        let mut d = dir_of(from);
        loop {
            let v = package(&join(d, &format!("vendor/{}", i.specifier)).unwrap_or_default());
            if !v.is_empty() { return v; }
            if d.is_empty() { break; }
            d = dir_of(d);
        }
        for (m, dir) in &self.mods {
            if let Some(rest) = i.specifier.strip_prefix(m.as_str()).filter(|r| m.is_empty() || r.is_empty() || r.starts_with('/')) {
                let d = join(dir, rest).unwrap_or_default();
                let v = package(&d);
                if !v.is_empty() { return v; }
            }
        }
        let std = !i.specifier.split('/').next().unwrap_or("").contains('.');
        vec![ImportTarget::Package { manager: if std { "std" } else { "go" }.into(), name: i.specifier.clone() }]
    }
    fn same_scope(&self, path: &str, p: &dyn ProjectView) -> Vec<String> {
        package_files(p, dir_of(path)).into_iter().filter(|f| f != path).collect()
    }
}
