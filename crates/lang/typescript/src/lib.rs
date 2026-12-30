//! TypeScript and JavaScript: extraction and module resolution.

mod definitions;
mod flow;
mod imports;
mod nodes;

use aperture_model::*;
use aperture_module_api::tree_sitter::{Language, Node, Tree};
use aperture_module_api::*;
use aperture_syntax_kit::{self as kit, *};
use nodes::*;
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

fn reexport(g:&CodeGraph,e:&Edge<'_>)->Option<bool>{
    (e.kind==EdgeKind::Imports && e.best() && e.detail().starts_with("re-export:") && matches!(g.at(e.from).lang(),"typescript"|"javascript") && g.at(e.to).kind==NodeKind::File).then(||e.confidence()>Confidence::Heuristic)
}
impl LanguageModule for TypeScript {
    fn predicates(&self) -> Vec<GraphPredicate> {
        vec![GraphPredicate {
            import_local: Some(reexport),
            schema: PredicateSchema::new("typescript.reexport", "reexports", &["file","file"], None),
            compute: |g,progress| {
                let mut rows = vec![];
                for (i, n) in g.files().filter(|(_,n)| matches!(n.lang(),"typescript"|"javascript")) {
                    progress.check()?;
                    for (edge,j) in g.out(i) {
                        let Some(certain)=reexport(g,&edge) else{continue};
                        let mut row = Assertion::new(vec![n.path().into(),g.at(j).path().into()], ());
                        row.certain = certain;
                        row.evidence.insert(format!("{}:{} {} {:?} {}",edge.path(),edge.line,edge.view().as_str(),edge.confidence(),edge.detail()));
                        rows.push(row);
                    }
                }
                Ok(PredicateBatch::complete("resolved TypeScript and JavaScript re-exports between project files",rows))
            },
        }]
    }
    fn id(&self) -> &'static str { "typescript" }
    fn version(&self) -> u32 { 15 }
    fn extension(&self, name: &str) -> Option<&'static str> { match name { "typescript" | "ts" => Some("ts"), "tsx" => Some("tsx"), "javascript" | "js" => Some("js"), _ => None } }
    fn extensions(&self) -> &'static [&'static str] { &EXTS }
    fn config_files(&self) -> &[&'static str] { &["tsconfig.json", "tsconfig.base.json", "tsconfig.app.json", "jsconfig.json", "package.json"] }
    fn parse(&self, path: &str, src: &str) -> Option<Tree> { kit::parse(&language(path).0, &using_as_name(src)) }
    fn extract(&self, path: &str, src: &str, tree: &Tree, limits: &Limits) -> FileFacts {
        let mut f = kit::extract(&TsRules(language(path).1), path, src, tree, limits);
        // `export { a }` and `module.exports = { a }` stand apart from `a`.
        let lists: std::collections::HashSet<String> = f.imports.iter().filter(|i| i.exported && i.specifier.is_empty()).flat_map(|i| i.names.iter().map(|n| n.name.clone())).collect();
        let shown: std::collections::HashSet<String> = f.defs.iter().filter(|d| d.parent.is_none() && (d.exported || lists.contains(&d.name))).map(|d| d.name.clone()).collect();
        // What is added to an object goes wherever the object goes.
        for d in f.defs.iter_mut().filter(|d| d.parent.is_none() && match &d.owner { Some(o) => shown.contains(o), None => lists.contains(&d.name) }) { (d.exported, d.public) = (true, true); }
        // In the Component Story Format each export of the file is a story, which
        // Storybook finds by itself.
        if path.rsplit('/').next().is_some_and(|n| n.contains(".stories.")) {
            for d in f.defs.iter_mut().filter(|d| d.parent.is_none() && d.exported) { d.metrics.push(("framework".into(), 1.0)); }
        }
        f
    }
    fn packages(&self, p: &dyn ProjectView) -> Vec<Package> { TsResolver::new(p).packages(p) }
    fn resolver(&self, p: &dyn ProjectView) -> std::sync::Arc<dyn ImportResolver> { std::sync::Arc::new(TsResolver::new(p)) }
    fn tokens(&self, path: &str, src: &str) -> Vec<(Span, u64)> { self.parse(path, src).map(|t| kit::tokens(&TsRules(language(path).1), src, &t)).unwrap_or_default() }
    fn frames(&self) -> &'static [(&'static str, &'static str)] { &[("", ""), ("function* _f() {\n", "\n}"), ("async function _f() {\n", "\n}"), ("class _C {\n", "\n}"), ("(", ")"), ("switch (_x) {\n", "\n}")] }
    fn semantics(&self) -> &'static Semantics { &SEMANTICS }
    fn vocabulary(&self) -> &'static Vocabulary { &VOCAB }
    fn library(&self) -> &'static str { include_str!("library.txt") }
}
/// `using` begins a declaration only where a name follows it on its line, and
/// is a name like any other elsewhere. The grammar takes it for the keyword
/// throughout, so there it parses another name of that length: positions stay
/// the same, and names are read from the text itself.
fn using_as_name(src: &str) -> std::borrow::Cow<'_, str> {
    const WORD: &str = "using";
    let part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
    let mut out = std::borrow::Cow::Borrowed(src);
    for (at, _) in src.match_indices(WORD) {
        let after = &src[at + WORD.len()..];
        if src[..at].ends_with(part) || after.starts_with(part) { continue; }
        let next = after.trim_start_matches([' ', '\t']);
        let word = &next[..next.find(|c| !part(c)).unwrap_or(next.len())];
        let declares = next.len() < after.len() && !word.is_empty() && !word.starts_with(|c: char| c.is_ascii_digit()) && !matches!(word, "in" | "of" | "instanceof" | "as" | "satisfies");
        if !declares { out.to_mut().replace_range(at..at + WORD.len(), "_sing"); }
    }
    out
}
static SEMANTICS: Semantics = Semantics {
    instance: &["this"], parent: &["super", "super()"], constructor: Some("constructor"),
    settings: &["json"], visibility: &["export", "default", "declare", "public"],
    sees: &["css"], types_vanish: true, declarations_merge: true, subtyping: Subtyping::Structural,
    ..Semantics::DEFAULT
};
static VOCAB: Vocabulary = Vocabulary {
    functions: FUNCTIONS,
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
    fn defs<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str, parent: Option<SymbolKind>, out: &mut Vec<Def<'t>>) { definitions::read(at, n, src, parent, out) }
    fn public(&self, d: &Def, _: Option<&DefFact>, _: &str) -> bool { d.exported && d.name.kind() != "private_property_identifier" }
    fn imports(&self, n: Node, src: &str, out: &mut Vec<ImportFact>) { imports::read(n, src, out) }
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
    /// `styles["is-open"]`, and the custom properties in `"var(--gap)"`.
    fn spelled<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str, out: &mut Vec<(Span, Ref)>) {
        if n.kind() != "string_fragment" { return; }
        let t = kit::text(n, src);
        let part = at.parent(n).and_then(|s| at.parent(s)).filter(|p| p.kind() == "subscript_expression" && p.child_by_field_name("index").map(|i| i.id()) == at.parent(n).map(|s| s.id()));
        if let Some(o) = part.and_then(|p| p.child_by_field_name("object")).filter(|o| o.kind() == "identifier") {
            out.push((span(n), Ref { kind: RefKind::Read, qualifier: Some(kit::text(o, src).into()) }));
        }
        let word = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
        for (i, _) in t.match_indices("--").filter(|(i, _)| !t[..*i].ends_with(word)) {
            let long = t[i..].find(|c| !word(c)).unwrap_or(t.len() - i);
            // `--save` of a command stands before a space or an equals sign.
            let whole = long == t.len() || t[..i].trim_end().ends_with("var(") || t[i + long..].trim_start().starts_with(':');
            if long > 2 && whole { out.push((Span::new(n.start_byte() + i, n.start_byte() + i + long), Ref { kind: RefKind::Read, qualifier: None })); }
        }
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
    /// `import styles from "./x.module.css"` gives all its classes.
    fn names_file(&self, _: &str, _: &str, name: &str, path: &str) -> bool { name == "default" && path.ends_with(".css") }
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
