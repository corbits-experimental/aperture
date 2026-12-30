//! CSS: classes, custom properties and keyframes, and who uses them. A file
//! `x.module.css` is a module, whose importers name its classes; the classes
//! of any other file are used by the text of a page.

use aperture_model::*;
use aperture_module_api::tree_sitter::{Node, Tree};
use aperture_module_api::*;
use aperture_syntax_kit::{self as kit, *};

pub struct Css;
struct CssRules;
impl LanguageModule for Css {
    fn id(&self) -> &'static str { "css" }
    fn version(&self) -> u32 { 1 }
    fn extension(&self, name: &str) -> Option<&'static str> { (name == "css").then_some("css") }
    fn extensions(&self) -> &'static [&'static str] { &["css"] }
    fn parse(&self, _: &str, src: &str) -> Option<Tree> { kit::parse(&tree_sitter_css::LANGUAGE.into(), &known(src)) }
    fn extract(&self, path: &str, src: &str, tree: &Tree, limits: &Limits) -> FileFacts {
        let mut f = kit::extract(&CssRules, path, src, tree, limits);
        let module = path.ends_with(".module.css");
        for d in &mut f.defs {
            // A name means the same wherever it is written, in a rule or not.
            d.parent = None;
            // The `@` of `@keyframes` is no decorator.
            d.metrics.clear();
            // Pages use these by name in their text.
            if !module && d.kind == SymbolKind::Selector { d.metrics.push(("framework".into(), 1.0)); }
        }
        let mut names: Vec<&String> = f.defs.iter().filter(|d| d.kind == SymbolKind::CustomProperty).map(|d| &d.name).collect();
        names.sort();
        names.dedup();
        let all: Vec<HoldFact> = names.into_iter().map(|n| HoldFact { of: NONE, name: format!("{FOR_ALL}{n}"), holds: n.clone() }).collect();
        f.holds.extend(all);
        f
    }
    fn resolver(&self, _: &dyn ProjectView) -> std::sync::Arc<dyn ImportResolver> { std::sync::Arc::new(CssResolver) }
    fn tokens(&self, path: &str, src: &str) -> Vec<(Span, u64)> { self.parse(path, src).map(|t| kit::tokens(&CssRules, src, &t)).unwrap_or_default() }
    fn frames(&self) -> &'static [(&'static str, &'static str)] { &[("", ""), ("a {\n", "\n}"), ("a { b: ", "; }")] }
    fn semantics(&self) -> &'static Semantics { &SEMANTICS }
    fn vocabulary(&self) -> &'static Vocabulary { &VOCAB }
}
static SEMANTICS: Semantics = Semantics { declarations_merge: true, ..Semantics::DEFAULT };
static VOCAB: Vocabulary = Vocabulary {
    functions: &[], branches: &[], nesting: &[], loops: &[], binary: &[], short_circuit: &[], calls: &["call_expression"], allocations: &[], parameters: &[], optional: &[],
    by_name: (&[], &[]), flow: &flow::Flow::NONE, models: "", implicit: &[], inert: &[],
};

/// The text with what the grammar does not know yet written so that it does,
/// every byte in its place: `(width <= 40em)`, `@container name (…)`.
fn known(src: &str) -> std::borrow::Cow<'_, str> {
    let mut out: Option<Vec<u8>> = None;
    for word in ["@media", "@container"] {
        for (i, _) in src.match_indices(word) {
            let from = i + word.len();
            let Some(end) = src[from..].find(['{', ';']).map(|n| n + from) else { continue };
            let text = &src[from..end];
            let mut put = |at: usize, b: u8| out.get_or_insert_with(|| src.as_bytes().to_vec())[at] = b;
            if word == "@container" && let Some(open) = text.find('(') && text[..open].trim() != "not" && !text[..open].contains('/') {
                for k in 0..open { if !text.as_bytes()[k].is_ascii_whitespace() { put(from + k, b' '); } }
            }
            // `(20em < width < 40em)` keeps its first bound out of sight.
            for part in text.match_indices('(').map(|p| p.0) {
                let inner = &text[part + 1..part + text[part..].find(')').unwrap_or(1)];
                let signs: Vec<usize> = inner.match_indices(['<', '>']).map(|s| s.0).collect();
                let Some(last) = signs.last() else { continue };
                if signs.len() > 1 { for k in 0..signs[0] + 1 + usize::from(inner[signs[0] + 1..].starts_with('=')) { put(from + part + 1 + k, b' '); } }
                put(from + part + 1 + last, b':');
                if inner[last + 1..].starts_with('=') { put(from + part + 1 + last + 1, b' '); }
            }
        }
    }
    match out.map(String::from_utf8) { Some(Ok(s)) => s.into(), _ => src.into() }
}

/// What these stand for in an `animation` is no name of keyframes.
const TIMING: [&str; 26] = ["none", "initial", "inherit", "unset", "revert", "auto", "linear", "ease", "ease-in", "ease-out", "ease-in-out", "step-start", "step-end", "infinite", "normal", "reverse", "alternate", "alternate-reverse", "forwards", "backwards", "both", "running", "paused", "replace", "add", "accumulate"];

/// The property that a value stands in.
fn property<'s>(at: Path<'_, '_>, n: Node, src: &'s str) -> Option<&'s str> {
    let d = at.0.iter().rev().find(|p| p.kind() == "declaration" && kit::span(**p).contains(&kit::span(n)))?;
    children(*d).find(|c| c.kind() == "property_name").map(|p| kit::text(p, src))
}
/// Is this class one of the page's own, as in `:global(.dark)`?
fn global(at: Path<'_, '_>, src: &str) -> bool {
    at.0.iter().any(|p| p.kind() == "pseudo_class_selector" && children(*p).any(|c| c.kind() == "arguments") && children(*p).any(|c| c.kind() == "class_name" && kit::text(c, src) == "global"))
}
impl Rules for CssRules {
    fn lang(&self) -> &'static str { "css" }
    fn is_identifier(&self, k: &str) -> bool { k == "plain_value" }
    fn is_literal(&self, k: &str) -> bool { k == "string_value" }
    fn values_matter(&self) -> bool { true }
    fn defs<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str, _: Option<SymbolKind>, out: &mut Vec<Def<'t>>) {
        match n.kind() {
            "class_name" if at.parent(n).is_some_and(|p| p.kind() == "class_selector") && !global(at, src) => {
                let Some(rule) = ancestor(at, n, &["rule_set"]) else { return };
                let name = kit::text(n, src);
                // `.card.open:hover .card` is one rule for `card`.
                let mut same = vec![];
                if let Some(s) = children(rule).find(|c| c.kind() == "selectors") { leaves(s, &["class_name"], &mut same); }
                if same.iter().any(|o| o.start_byte() < n.start_byte() && kit::text(*o, src) == name && o.parent().is_some_and(|p| p.kind() == "class_selector")) { return; }
                out.push(Def { body: children(rule).find(|c| c.kind() == "block"), ..Def::new(SymbolKind::Selector, n, rule, false) });
            }
            "property_name" if kit::text(n, src).starts_with("--") => if let Some(d) = at.parent(n).filter(|p| p.kind() == "declaration") { out.push(Def::new(SymbolKind::CustomProperty, n, d, false)) },
            "keyframes_name" => if let Some(k) = at.parent(n) { out.push(Def { body: children(k).find(|c| c.kind() == "keyframe_block_list"), ..Def::new(SymbolKind::Keyframes, n, k, false) }) },
            _ => {}
        }
    }
    fn imports(&self, n: Node, src: &str, out: &mut Vec<ImportFact>) {
        let quoted = |n: Node| kit::text(n, src).trim_matches(['"', '\'']).to_string();
        let mut push = |specifier: String, names| if !specifier.is_empty() && !specifier.contains("//") {
            out.push(ImportFact { specifier, mechanism: ImportMechanism::Include, names, span: kit::span(n), in_def: None, exported: false, public: false, hidden: false });
        };
        match n.kind() {
            "import_statement" => {
                let Some(first) = n.named_child(0) else { return };
                let mut v = vec![];
                leaves(first, &["string_value", "plain_value"], &mut v);
                if first.kind() == "string_value" { v = vec![first]; }
                if let Some(s) = v.first() { push(quoted(*s), vec![ImportedName { name: "*".into(), alias: String::new() }]); }
            }
            "declaration" if children(n).any(|c| c.kind() == "property_name" && kit::text(c, src) == "composes") => {
                let Some(from) = children(n).find(|c| c.kind() == "string_value") else { return };
                let names = children(n).filter(|c| c.kind() == "plain_value").map(|c| kit::text(c, src)).take_while(|t| *t != "from").map(|t| ImportedName { name: t.into(), alias: String::new() }).collect();
                push(quoted(from), names);
            }
            _ => {}
        }
    }
    fn locals<'t>(&self, _: Path<'_, 't>, _: Node<'t>, _: &str, _: &mut Vec<Local>) {}
    fn reference<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str) -> Option<Ref> {
        let t = kit::text(n, src);
        let kind = match property(at, n, src) {
            _ if t.starts_with("--") => RefKind::Read,
            Some("composes") if t != "from" => RefKind::Extends,
            Some(p) if p.ends_with("animation") || p.ends_with("animation-name") => if TIMING.contains(&t) { return None } else { RefKind::Read },
            _ => return None,
        };
        Some(Ref { kind, qualifier: None })
    }
}

struct CssResolver;
impl ImportResolver for CssResolver {
    fn resolve(&self, from: &str, import: &ImportFact, p: &dyn ProjectView) -> Vec<ImportTarget> {
        let s = import.specifier.split(['?', '#']).next().unwrap_or("");
        // `"base.css"` stands beside this file, as `"./base.css"` does; without
        // such a file it is one of a package.
        let beside = join(dir_of(from), s).filter(|f| p.exists(f));
        vec![match beside { Some(f) => ImportTarget::File(f), None if s.starts_with('.') => return vec![], None => ImportTarget::Package { manager: "npm".into(), name: s.into() } }]
    }
}
