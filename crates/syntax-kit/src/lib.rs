//! The shared syntactic extractor. A language supplies [`Rules`]; this walks
//! the tree once and builds [`FileFacts`].

pub mod types;
pub use types::{Dialect, Pat, Types};
mod mend;
pub mod pattern;

use aperture_model::*;
use aperture_module_api::NESTING;
use aperture_module_api::tree_sitter::{Node, Parser, Tree};
use rustc_hash::FxHashMap;

pub struct Def<'t> {
    pub kind: SymbolKind,
    /// The name's node, or none for a synthesized name.
    pub name: Node<'t>,
    pub name_text: Option<String>,
    pub owner: Option<String>,
    /// Whole construct, including `export` and decorators.
    pub outer: Node<'t>,
    pub params: Option<Node<'t>>,
    pub body: Option<Node<'t>>,
    pub exported: bool,
}
impl<'t> Def<'t> {
    /// One without an owner, parameters or a body.
    pub fn new(kind: SymbolKind, name: Node<'t>, outer: Node<'t>, exported: bool) -> Self { Def { kind, name, name_text: None, owner: None, outer, params: None, body: None, exported } }
    /// With the parameters and the body of this function or class.
    pub fn of(self, function: Option<Node<'t>>) -> Self {
        let field = |f| function.and_then(|n| n.child_by_field_name(f));
        Def { params: field("parameters"), body: field("body"), ..self }
    }
    pub fn owned_by(self, owner: Option<String>) -> Self { Def { owner, ..self } }
}
/// A name bound locally and the bytes in which it hides outer names.
pub struct Local { pub name: String, pub scope: Span }

/// `qualifier` is what stands before the name, `?` if the walk is to find out, or
/// `: T` for a part of the type `T`.
pub struct Ref { pub kind: RefKind, pub qualifier: Option<String> }

/// The nodes from the root to the one being visited. Tree-sitter finds a parent
/// by searching from the root, past every earlier sibling; this just looks it up.
#[derive(Clone, Copy)]
pub struct Path<'a, 't>(pub &'a [Node<'t>]);
impl<'t> Path<'_, 't> {
    pub fn parent(&self, n: Node<'t>) -> Option<Node<'t>> {
        match self.0.iter().rposition(|x| x.id() == n.id()) { Some(i) => Some(self.0[i.checked_sub(1)?]), None => n.parent() }
    }
}

/// Everything grammar-specific about extraction.
pub trait Rules {
    fn lang(&self) -> &'static str;
    fn defs<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str, parent: Option<SymbolKind>, out: &mut Vec<Def<'t>>);
    fn imports(&self, n: Node, src: &str, out: &mut Vec<ImportFact>);
    /// See [`DefFact::public`], where it is not the same as `exported`.
    /// `within` is the definition around it.
    fn public(&self, d: &Def, _within: Option<&DefFact>, _src: &str) -> bool { d.exported }
    /// See [`FileFacts::offers`].
    fn offers(&self, _root: Node, _src: &str) -> Option<Vec<String>> { None }
    fn locals<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str, out: &mut Vec<Local>);
    /// Names that this function takes from outside though it assigns them, as
    /// `global x` says; seen before the first assignment.
    fn lifts<'t>(&self, _at: Path<'_, 't>, _n: Node<'t>, _src: &str, _out: &mut Vec<Local>) {}
    /// Called for identifier-like leaves that are not definition names.
    fn reference<'t>(&self, at: Path<'_, 't>, n: Node<'t>, src: &str) -> Option<Ref>;
    /// For a name in an import that is not itself imported: what leads there,
    /// as `a` in `use a::b::c` leads to `b`.
    fn on_the_way<'t>(&self, _at: Path<'_, 't>, _n: Node<'t>, _src: &str) -> Option<Ref> { None }
    /// A name without what only the grammar needs: `r#type`.
    fn plain<'a>(&self, name: &'a str) -> &'a str { name }
    /// A call that runs a function of another name than it says: the name and
    /// what stands before it.
    fn runs<'t>(&self, _at: Path<'_, 't>, _n: Node<'t>, _src: &str) -> Option<(&'static str, String)> { None }
    /// Giving a variable a value makes it, so a second time is a use of it.
    fn made_by_value(&self) -> bool { false }
    /// Written in a function, but run where that is defined: `def f(x=now())`.
    fn runs_before<'t>(&self, _at: Path<'_, 't>, _n: Node<'t>) -> bool { false }
    fn is_comment(&self, kind: &str) -> bool { kind.ends_with("comment") }
    /// Names that a literal spells out, as in `"{total}"`, and what each is
    /// used as.
    fn spelled<'t>(&self, _at: Path<'_, 't>, _literal: Node<'t>, _src: &str, _out: &mut Vec<(Span, Ref)>) {}
    fn is_identifier(&self, kind: &str) -> bool { kind.ends_with("identifier") }
    fn is_literal(&self, kind: &str) -> bool {
        kind.contains("string") || kind.contains("number") || kind.contains("integer") || kind.contains("float")
            || kind.contains("char") || kind.contains("literal") || matches!(kind, "true" | "false" | "null" | "nil" | "none")
    }
    /// Are two pieces that differ only in their values two different things, as
    /// in a style sheet?
    fn values_matter(&self) -> bool { false }
    /// Names a part by the very name of what it holds: `{ db }`.
    fn is_use<'t>(&self, _at: Path<'_, 't>, _n: Node<'t>) -> bool { false }
    /// Attributes that may stand between a doc comment and its definition.
    /// How many other interfaces an interface takes over, wherever they are.
    fn takes_over(&self, _d: &Def) -> usize { 0 }
    fn is_attribute(&self, _kind: &str) -> bool { false }
    /// A documentation string written as code (Python).
    fn docstring<'t>(&self, _def_body: Node<'t>) -> Option<Node<'t>> { None }
    /// Where the grammar says what a name holds.
    fn types(&self) -> Types { Types::default() }
    /// A function whose result a test runner passes to parameters of a name:
    /// that name, and the one of the function.
    fn fixture<'t>(&self, _n: Node<'t>, _src: &str) -> Option<(String, String)> { None }
    /// Do not descend, and do not read identifiers, below this node.
    fn skip(&self, _n: Node) -> bool { false }
}

pub fn parse(lang: &tree_sitter::Language, src: &str) -> Option<Tree> {
    let mut p = Parser::new();
    p.set_language(lang).ok()?;
    let clean = without_markers(src);
    let src = clean.as_deref().unwrap_or(src);
    let t = p.parse(src, None)?;
    Some(mend::mend(&mut p, src, t))
}
/// Lines that Git writes into a file with a merge conflict.
pub fn is_conflict_marker(line: &str) -> bool { ["<<<<<<< ", "||||||| ", ">>>>>>> "].iter().any(|m| line.starts_with(m)) || line.trim_end_matches('\r') == "=======" }
/// The text with conflict markers blanked, so that both sides are still
/// understood and every position stays the same. None if there is no conflict.
fn without_markers(src: &str) -> Option<String> {
    if !src.starts_with("<<<<<<< ") && !src.contains("\n<<<<<<< ") || !src.contains("\n>>>>>>> ") { return None; }
    Some(src.split_inclusive('\n').map(|l| if is_conflict_marker(l.trim_end_matches('\n')) { let n = l.trim_end_matches(['\n', '\r']).len(); " ".repeat(n) + &l[n..] } else { l.to_string() }).collect())
}
pub fn text<'a>(n: Node, src: &'a str) -> &'a str {
    src.get(n.byte_range()).unwrap_or("")
}
pub fn span(n: Node) -> Span {
    Span::new(n.start_byte(), n.end_byte())
}
pub fn children(n: Node) -> impl Iterator<Item = Node> {
    // Indexed access is linear in the index, so collect with a cursor.
    let mut c = n.walk();
    n.named_children(&mut c).collect::<Vec<_>>().into_iter()
}
pub fn ancestor<'t>(at: Path<'_, 't>, n: Node<'t>, kinds: &[&str]) -> Option<Node<'t>> {
    let mut x = n;
    loop {
        // From here on the way up is known.
        if let Some(i) = at.0.iter().rposition(|y| y.id() == x.id()) { return at.0[..i].iter().rev().find(|y| kinds.contains(&y.kind())).copied(); }
        x = x.parent()?;
        if kinds.contains(&x.kind()) { return Some(x); }
    }
}
/// Every identifier leaf below `n` whose kind is listed.
pub fn leaves<'t>(n: Node<'t>, kinds: &[&str], out: &mut Vec<Node<'t>>) {
    let mut stack = vec![n];
    while let Some(x) = stack.pop() {
        if kinds.contains(&x.kind()) { out.push(x) }
        stack.extend(children(x));
    }
}

struct Tok { start: u32, text: u64, norm: u64, comment: bool, name: bool }

pub const SIGNATURE: Limit = Limit::new("signature_bytes", 400, "Length of a definition's signature; the rest of it is cut off.").within(20, 100_000).indexed();
pub const PACKED: Limit = Limit::new("packed_line", 1_000, "Length of a line from which it looks like the work of a bundler. A file that is mostly such lines is left out of reports, and data is not followed through it.").within(100, 1_000_000).indexed();
/// Did a bundler write this?
pub fn packed(src: &str, limits: &Limits) -> bool {
    // A long text in a line of its own, such as a picture, is no code.
    let code = |l: &str| l.bytes().filter(|b| b"(){};,".contains(b)).count() * 40 > l.len();
    src.len() > 20_000 && 2 * src.split('\n').filter(|l| l.len() >= limits.size(&PACKED) && code(l)).map(str::len).sum::<usize>() > src.len()
}
pub const LIMITS: &[&Limit] = &[&SIGNATURE, &PACKED, &types::LONG, &pattern::STEPS];

pub fn extract(rules: &dyn Rules, path: &str, src: &str, tree: &Tree, limits: &Limits) -> FileFacts {
    // Looking up a parent costs time in proportion to depth, so generated
    // monsters are cut off instead of stalling the whole index.
    let (nesting, long) = (limits.of(&NESTING) as u32, limits.size(&SIGNATURE));
    let mut f = FileFacts { lang: rules.lang().into(), line_starts: line_starts(src), bytes: src.len() as u32, ..Default::default() };
    f.generated = is_generated(path, src) || packed(src, limits);
    let mut names: FxHashMap<String, u32> = FxHashMap::default();
    let mut locals: FxHashMap<String, Vec<Span>> = FxHashMap::default();
    let mut lifted: rustc_hash::FxHashSet<(String, Span)> = Default::default();
    let mut toks: Vec<Tok> = Vec::new();
    let mut raw_refs: Vec<(Span, Ref, Option<&'static str>, u32)> = Vec::new();
    let mut path: Vec<Node> = Vec::new();
    let mut attrs: Vec<Option<u32>> = vec![None];
    let mut import_leaves: Vec<Span> = Vec::new();
    let mut ways: Vec<(Span, Ref, u32)> = Vec::new();
    let mut raw_comments: Vec<Node> = Vec::new();
    let mut docstrings: Vec<(Span, Option<u32>)> = Vec::new();
    let mut leads: FxHashMap<u32, u32> = FxHashMap::default();
    let mut def_names: rustc_hash::FxHashSet<usize> = Default::default();
    let mut open: Vec<(u32, u32)> = Vec::new(); // (def index, end byte)
    let (mut ds, mut ls, mut spelled) = (Vec::new(), Vec::new(), Vec::new());

    f.parse_errors = aperture_module_api::left_out(tree).len() as u32;
    f.offers = rules.offers(tree.root_node(), src);
    if let Some(d) = rules.docstring(tree.root_node()) {
        docstrings.push((span(d), None));
    }
    let mut reader = types::Reader::new(rules.types(), limits.size(&types::LONG));
    let (by_value, mut valued) = (rules.made_by_value(), rustc_hash::FxHashSet::default());
    let mut depth = 0u32;
    let mut c = tree.walk();
    'walk: loop {
        let n = c.node();
        path.truncate(depth as usize);
        path.push(n);
        let at = Path(&path);
        attrs.truncate(depth as usize + 1);
        if attrs.len() <= depth as usize { attrs.push(None); }
        while open.last().is_some_and(|o| o.1 <= n.start_byte() as u32) {
            open.pop();
        }
        if n.is_error() || n.is_missing() {
            f.parse_errors += 1;
        }
        let kind = n.kind();
        let mut descend = depth < nesting;
        if !descend && n.child_count() > 0 { f.parse_errors += 1; }
        if rules.is_comment(kind) {
            raw_comments.push(n);
            toks.push(Tok { start: n.start_byte() as u32, text: 0, norm: 0, comment: true, name: false });
            descend = false;
        } else {
            let parent = open.last().map(|o| f.defs[o.0 as usize].kind);
            let within = open.last().map(|o| o.0);
            let mut made = None;
            if rules.is_attribute(kind) { attrs[depth as usize].get_or_insert(n.start_byte() as u32); }
            rules.defs(at, n, src, parent, &mut ds);
            // Several names in one declaration (`Price, Count int`) stand side
            // by side, though they share a span.
            for d in ds.drain(..) {
                let i = f.defs.len() as u32;
                let outer = span(d.outer);
                let embeds = rules.takes_over(&d);
                let public = rules.public(&d, within.map(|w| &f.defs[w as usize]), src);
                let name = d.name_text.unwrap_or_else(|| rules.plain(text(d.name, src)).to_string());
                if name.is_empty() || by_value && matches!(d.kind, SymbolKind::Variable | SymbolKind::Constant | SymbolKind::Property) && !valued.insert((within, name.clone())) { continue; }
                // An impl block has no name of its own; it mentions a type.
                if d.kind != SymbolKind::Impl { def_names.insert(d.name.start_byte()); }
                if let Some(a) = attrs[depth as usize] { leads.entry(a).or_insert(i); }
                leads.entry(outer.start).or_insert(i);
                if let Some(s) = d.body.and_then(|b| rules.docstring(b)) { docstrings.push((span(s), Some(i))); }
                let sig_end = d.body.map_or(outer.end as usize, |b| b.start_byte()).max(outer.start as usize);
                f.defs.push(DefFact {
                    name, kind: d.kind, name_span: span(d.name), span: outer, parent: within, owner: d.owner,
                    signature: signature(src.get(outer.start as usize..sig_end).unwrap_or(""), long),
                    params_hash: d.params.map_or(0, |p| stable_hash(squash(text(p, src)).as_bytes()) as u32),
                    exported: d.exported, public, ast_hash: 0, text_hash: 0, shape_hash: 0, fingerprint: vec![], nodes: 0,
                    metrics: if run_elsewhere(src.get(attrs[depth as usize].unwrap_or(outer.start).min(outer.start) as usize..d.name.start_byte()).unwrap_or("")) { vec![("framework".into(), 1.0)] } else if let n @ 1.. = embeds { vec![("embeds".into(), n as f64)] } else { vec![] },
                });
                open.push((i, outer.end));
                made = Some(i);
            }
            rules.imports(n, src, &mut f.imports);
            rules.locals(at, n, src, &mut ls);
            reader.visit(at, n, src, made, within, &f.defs, &ls, &locals);
            if let Some((name, by)) = rules.fixture(n, src) { reader.keep(None, format!("{GIVEN}{name}"), Some(by), true); }
            for l in ls.drain(..) { if lifted.is_empty() || !lifted.contains(&(l.name.clone(), l.scope)) { locals.entry(l.name).or_default().push(l.scope); } }
            rules.lifts(at, n, src, &mut ls);
            lifted.extend(ls.drain(..).map(|l| (l.name, l.scope)));
            if rules.skip(n) { descend = false; }
            let (literal, identifier) = (rules.is_literal(kind), rules.is_identifier(kind));
            if n.child_count() == 0 || literal || identifier {
                let t = stable_hash(text(n, src).as_bytes());
                let is_name = def_names.contains(&n.start_byte());
                let norm = if rules.values_matter() && !is_name { t } else if identifier || is_name && rules.values_matter() { 1 } else if literal { 2 } else { t };
                if n.end_byte() > n.start_byte() {
                    toks.push(Tok { start: n.start_byte() as u32, text: t, norm, comment: false, name: is_name });
                }
                if literal {
                    rules.spelled(at, n, src, &mut spelled);
                    raw_refs.extend(spelled.drain(..).map(|(s, r)| (s, r, None, open.last().map_or(NONE, |o| o.0))));
                }
                // Interpolated strings contain code: still look inside them.
                descend &= n.child_count() > 0;
                if identifier && f.imports.last().is_some_and(|i| i.span.contains(&span(n))) {
                    import_leaves.push(span(n));
                    if let Some(r) = rules.on_the_way(at, n, src) { ways.push((span(n), r, open.last().map_or(NONE, |o| o.0))); }
                }
                if identifier && (!is_name || rules.is_use(at, n))
                    && let Some(mut r) = rules.reference(at, n, src) {
                        // `: Row` as it is written there.
                        if let Some(t) = r.qualifier.as_deref().and_then(|q| q.strip_prefix(": ")) { r.qualifier = Some(reader.typed(t).map_or("?".into(), |t| format!(":{t}"))); }
                        else if r.qualifier.as_deref() == Some("?") && let Some(q) = reader.object(at, n, src, &locals) { r.qualifier = Some(q); }
                        // `K::width()` asks the bound of `K`.
                        if let Some(q) = r.qualifier.as_deref().and_then(|q| reader.generic(q)) { r.qualifier = Some(q); }
                        let other = if r.kind == RefKind::Call { rules.runs(at, n, src) } else { None };
                        let name = other.map(|(name, of)| { r.qualifier = Some(of); name });
                        let mut of = open.last().map_or(NONE, |o| o.0);
                        if let Some(d) = f.defs.get(of as usize).filter(|d| d.kind.is_callable()) && rules.runs_before(at, n) { of = d.parent.unwrap_or(NONE); }
                        raw_refs.push((span(n), r, name, of));
                    }
            }
        }
        if n.is_named() && !rules.is_attribute(kind) { attrs[depth as usize] = None; }
        if descend && c.goto_first_child() { depth += 1; continue; }
        loop {
            if c.goto_next_sibling() { break; }
            if !c.goto_parent() { break 'walk; }
            depth -= 1;
        }
    }

    let known = raw_refs.len();
    raw_refs.extend(reader.take_parts().into_iter().map(|(s, of, d)| (s, Ref { kind: RefKind::Read, qualifier: Some(of) }, None, d)));
    if raw_refs.len() > known { raw_refs.sort_by_key(|r| r.0.start); }

    // Pair each imported name with the identifier that spells it.
    let mut taken: rustc_hash::FxHashSet<u32> = Default::default();
    for (i, m) in f.imports.iter().enumerate() {
        let from = import_leaves.partition_point(|l| l.start < m.span.start);
        for (k, n) in m.names.iter().enumerate().filter(|(_, n)| n.name != "*") {
            // The last one: in `a::b::b` the name follows its path.
            // In `use a::{b::X, X as Y}` each spelling is used once.
            let same = import_leaves[from..].iter().take_while(|l| l.start < m.span.end).filter(|l| rules.plain(l.text(src)) == n.name && !taken.contains(&l.start));
            if let Some(l) = same.last() { taken.insert(l.start); f.import_sites.push((i as u32, k as u32, *l)); }
        }
    }
    // Imports know which definition they sit in only after the walk.
    for i in &mut f.imports {
        i.in_def = innermost(&f.defs, &i.span);
    }
    // Disjoint and in order, so each lookup is a binary search.
    let mut import_spans: Vec<Span> = f.imports.iter().map(|i| i.span).collect();
    import_spans.sort();
    import_spans.dedup();
    let mut intern = |s: &str, names_out: &mut Vec<String>| -> u32 {
        if let Some(i) = names.get(s) { return *i; }
        names_out.push(s.to_string());
        names.insert(s.to_string(), names_out.len() as u32 - 1);
        names_out.len() as u32 - 1
    };
    for (s, r, name, in_def) in raw_refs {
        let k = import_spans.partition_point(|i| i.start <= s.start);
        if import_spans[..k].iter().rev().take(4).any(|i| i.contains(&s)) { continue; }
        let t = rules.plain(s.text(src));
        // A local variable hides an outer name, unless this is a member (`x.name`).
        let head = r.qualifier.as_deref().map(first_segment).unwrap_or(t);
        // Nor does it hide the module in `project::load()`; a type does.
        let path = head.starts_with(|c: char| c.is_lowercase()) && if r.qualifier.is_some() { src[..s.start as usize].ends_with("::") } else { src[s.end as usize..].starts_with("::") };
        let hidden = !path && locals.get(head).is_some_and(|v| v.iter().any(|l| l.contains(&s)));
        if hidden && r.qualifier.is_none() {
            // `let write = self.write; write(x)`: what the name stands for is run.
            let Some(stands) = (r.kind == RefKind::Call).then(|| reader.stands(t, s.start, &locals)).flatten() else { continue };
            let (of, name) = match stands.rfind(['.', ':']) { Some(i) => (intern(stands[..i].trim_end_matches(':'), &mut f.names), &stands[i + 1..]), None => (NONE, &stands[..]) };
            let name = intern(name, &mut f.names);
            f.refs.push(RefFact { name, qualifier: of, span: s, kind: r.kind, in_def });
            continue;
        }
        let name = intern(name.unwrap_or(t), &mut f.names);
        // `?` marks a receiver that is a local value of which nothing is known.
        let told = r.qualifier.as_deref().filter(|q| (hidden || !path && reader.loose(head, s.start).is_some()) && !q.starts_with(':')).map(|q| reader.before(q, s.start, &locals).unwrap_or_else(|| "?".into()));
        let qualifier = told.or(r.qualifier).map_or(NONE, |q| intern(&q, &mut f.names));
        f.refs.push(RefFact { name, qualifier, span: s, kind: r.kind, in_def });
    }

    for (s, r, in_def) in ways {
        if taken.contains(&s.start) { continue; }
        let qualifier = r.qualifier.map_or(NONE, |q| intern(&q, &mut f.names));
        let name = intern(rules.plain(s.text(src)), &mut f.names);
        f.refs.push(RefFact { name, qualifier, span: s, kind: r.kind, in_def });
    }
    f.holds = reader.done();
    fingerprints(&mut f, &toks);
    for d in &mut f.defs { d.text_hash = stable_hash(&src.as_bytes()[d.span.start as usize..d.span.end as usize]); }
    comments(rules, src, &mut f, &raw_comments, docstrings, &toks, &leads);
    f
}

/// Normalized leaves in order; see `LanguageModule::tokens`.
pub fn tokens(rules: &dyn Rules, src: &str, tree: &Tree) -> Vec<(Span, u64)> {
    let mut out = Vec::new();
    let mut c = tree.walk();
    loop {
        let n = c.node();
        let k = n.kind();
        let (id, lit) = (rules.is_identifier(k), rules.is_literal(k));
        let skip = rules.is_comment(k);
        if !skip && (n.child_count() == 0 || id || lit) && n.end_byte() > n.start_byte() {
            out.push((span(n), if id && !rules.values_matter() { 1 } else if lit && !rules.values_matter() { 2 } else { stable_hash(text(n, src).as_bytes()) }));
        }
        if !skip && !lit && c.goto_first_child() { continue; }
        loop {
            if c.goto_next_sibling() { break; }
            if !c.goto_parent() { return out; }
        }
    }
}

/// Whether an attribute or decorator hands this definition to something that
/// calls it by other means than its name: a test runner, a web framework, C.
fn run_elsewhere(before: &str) -> bool {
    const INERT: [&str; 39] = ["macro_export", "macro_use", "derive", "allow", "expect", "warn", "deny", "forbid", "doc", "cfg", "cfg_attr", "inline", "must_use", "deprecated", "repr", "cold", "track_caller", "non_exhaustive", "automatically_derived", "rustfmt", "target_feature",
        "staticmethod", "classmethod", "property", "dataclass", "dataclasses", "functools", "overload",
        "abstractmethod", "abc", "override", "final", "typing", "contextlib", "contextmanager", "asynccontextmanager", "cached_property", "lru_cache", "wraps"];
    before.lines().map(str::trim_start).filter_map(|l| l.strip_prefix("#[").or_else(|| l.strip_prefix('@'))).any(|a| {
        let end = a.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(a.len());
        !a[..end].is_empty() && !INERT.contains(&&a[..end])
    })
}
fn first_segment(q: &str) -> &str {
    q.split(['.', ':']).next().unwrap_or(q)
}
pub fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn signature(s: &str, long: usize) -> String {
    let mut t = squash(s);
    while let Some(c) = t.chars().last().filter(|c| matches!(c, '{' | ':' | '=' | ';' | ' ')) {
        t.truncate(t.len() - c.len_utf8());
    }
    if t.len() > long {
        let cut = (0..=long).rev().find(|i| t.is_char_boundary(*i)).unwrap_or(0);
        t.truncate(cut);
        t.push('…');
    }
    t
}
fn is_generated(path: &str, src: &str) -> bool {
    let head: String = src.chars().take(600).collect();
    path.ends_with(".min.js") || path.ends_with(".pb.go") || path.contains(".generated.")
        || head.contains("@generated") || head.contains("DO NOT EDIT")
}

pub const MINHASHES: usize = 32;
const GRAM: usize = 5;
fn fingerprints(f: &mut FileFacts, toks: &[Tok]) {
    for d in &mut f.defs {
        let a = toks.partition_point(|t| t.start < d.span.start);
        let b = toks.partition_point(|t| t.start < d.span.end);
        let (mut ast, mut shape, mut norm) = (StableHasher::default(), StableHasher::default(), Vec::new());
        for t in toks[a..b].iter().filter(|t| !t.comment) {
            let own = t.name && t.start == d.name_span.start;
            ast.write_u64(if own { 0 } else { t.text });
            shape.write_u64(t.norm);
            norm.push(t.norm);
        }
        d.ast_hash = ast.finish();
        d.shape_hash = shape.finish();
        d.nodes = norm.len() as u32;
        if norm.len() >= 30 && !matches!(d.kind, SymbolKind::Module) {
            let mut m = [u32::MAX; MINHASHES];
            for w in norm.windows(GRAM) {
                let mut h = StableHasher::default();
                w.iter().for_each(|x| h.write_u64(*x));
                let h = h.finish();
                let (lo, hi) = (h as u32, (h >> 32) as u32 | 1);
                for (i, slot) in m.iter_mut().enumerate() {
                    *slot = (*slot).min(mix(lo.wrapping_add(hi.wrapping_mul(i as u32)) as u64) as u32);
                }
            }
            d.fingerprint = m.to_vec();
        }
    }
}

const MARKERS: [&str; 9] = ["TODO", "FIXME", "HACK", "XXX", "BUG", "SAFETY", "NOTE", "DEPRECATED", "PERF"];
fn markers(t: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in t.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
        if MARKERS.contains(&w) && !out.iter().any(|o| o == w) { out.push(w.into()); }
    }
    if t.contains("@deprecated") && !out.iter().any(|o| o == "DEPRECATED") { out.push("DEPRECATED".into()); }
    out
}
fn comments(rules: &dyn Rules, src: &str, f: &mut FileFacts, raw: &[Node], docs: Vec<(Span, Option<u32>)>, toks: &[Tok], leads: &FxHashMap<u32, u32>) {
    let _ = rules;
    let line_start = |b: u32| f.line_starts[f.line_of(b) as usize - 1];
    let alone = |s: &Span| src.get(line_start(s.start) as usize..s.start as usize).unwrap_or("").trim().is_empty();
    let trim = |n: &Node| { // some grammars include the newline in a line comment
        let t = text(*n, src);
        Span::new(n.start_byte(), n.start_byte() + t.trim_end_matches(['\n', '\r']).len())
    };
    // Join consecutive line comments at the same indentation.
    let mut blocks: Vec<Span> = Vec::new();
    for n in raw {
        let s = trim(n);
        if let Some(l) = blocks.last_mut() {
            let line = |x: &Span| !x.text(src).starts_with("/*");
            let inner = |x: &Span| x.text(src).starts_with("//!");
            if line(l) && line(&s) && inner(l) == inner(&s) && f.line_of(s.start) == f.line_of(l.end) + 1 && alone(l) && alone(&s)
                && s.start - line_start(s.start) == l.start - line_start(l.start)
            {
                l.end = s.end;
                continue;
            }
        }
        blocks.push(s);
    }
    let first_code = toks.iter().find(|t| !t.comment).map_or(u32::MAX, |t| t.start);
    let mut out = Vec::new();
    for s in blocks {
        let raw = s.text(src);
        let next = toks[toks.partition_point(|t| t.start < s.end)..].iter().find(|t| !t.comment).map(|t| t.start);
        let gap = next.map_or(99, |n| f.line_of(n).saturating_sub(f.line_of(s.end.max(1) - 1)));
        let holder = innermost(&f.defs, &s);
        let lead = next.and_then(|n| leads.get(&n)).copied().filter(|_| gap <= 1 && alone(&s));
        let (placement, target) = if raw.starts_with("//!") {
            if holder.is_some() { (CommentPlacement::LeadingDoc, holder) } else { (CommentPlacement::FileHeader, None) }
        } else if raw.starts_with("#!") && s.start == 0 {
            (CommentPlacement::FileHeader, None)
        } else if let Some(d) = lead {
            (CommentPlacement::LeadingDoc, Some(d))
        } else if !alone(&s) {
            // Prefer a definition that ends on this line (`field: T, // why`).
            let line = f.line_of(s.start);
            let on = f.defs.iter().enumerate().filter(|(_, d)| d.span.end <= s.start && f.line_of(d.span.end.max(1) - 1) == line).max_by_key(|(_, d)| (d.span.end, d.span.start)).map(|(i, _)| i as u32);
            (CommentPlacement::Trailing, on.or(holder))
        } else if holder.is_some() {
            (CommentPlacement::Inner, holder)
        } else if s.start < first_code && s.start < 4096 {
            (CommentPlacement::FileHeader, None)
        } else {
            (CommentPlacement::Detached, None)
        };
        let t = clean(raw);
        out.push(CommentFact { span: s, placement, target, markers: markers(&t), text: t });
    }
    for (s, target) in docs {
        let t = clean(s.text(src).trim_start_matches(['r', 'R', 'u', 'U', 'b', 'f']).trim_matches(['"', '\'']));
        let placement = if target.is_some() { CommentPlacement::LeadingDoc } else { CommentPlacement::FileHeader };
        out.push(CommentFact { span: s, placement, target, markers: markers(&t), text: t });
    }
    out.sort_by_key(|c| c.span);
    f.comments = out;
}
fn clean(raw: &str) -> String {
    let body = raw.strip_prefix("/*").map(|r| r.strip_suffix("*/").unwrap_or(r)).unwrap_or(raw);
    let block = raw.starts_with("/*");
    let v: Vec<&str> = body.lines().map(|l| {
        let l = l.trim();
        let l = if block { l.trim_start_matches(['*', '!']) } else {
            ["///", "//!", "//", "#!", "#"].iter().find_map(|p| l.strip_prefix(p)).unwrap_or(l)
        };
        l.strip_prefix(' ').unwrap_or(l).trim_end()
    }).collect();
    v.join("\n").trim().to_string()
}

/// Join `a/b` and `../c` without touching the disk. None if it leaves the root.
pub fn join(dir: &str, rel: &str) -> Option<String> {
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for p in rel.split('/') {
        match p {
            "" | "." => {}
            ".." => { parts.pop()?; }
            p => parts.push(p),
        }
    }
    Some(parts.join("/"))
}
/// Is `path` this directory or in it? All is in the empty one.
pub fn inside(path: &str, dir: &str) -> bool { dir.is_empty() || path.strip_prefix(dir).is_some_and(|r| r.is_empty() || r.starts_with('/')) }
pub fn dir_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}
