//! Search by example: code with holes, matched against syntax trees.
//!
//! `$X` stands for one node, `$$$X` for any number of them, `$_` and `$$$`
//! for the same without a name. A name used twice must stand for the same
//! code. `$X = f()` also finds declarations that begin with it, such as
//! `const x = f()`. Layout, comments, commas and semicolons do not matter.
//! Keywords and types that the pattern leaves out (`async`, `f<T>()`, `: T`)
//! are allowed; every other extra part is not. In the arguments of a macro,
//! which have no syntax of their own, `$X` is all up to the next comma.

use crate::{span, text};
use aperture_module_api::NESTING;
use aperture_model::*;
use aperture_module_api::tree_sitter::{Node, Tree};

const ONE: &str = "__apX_";
const MANY: &str = "__apM_";
/// Several `$$$` in one list can be split in many ways; give up on the absurd.
pub(crate) const STEPS: Limit = Limit::new("pattern_steps", 200_000, "Ways to fit a pattern to one piece of code that are tried; beyond that it does not match.").within(100, 100_000_000);

#[derive(Debug)]
enum P {
    One(String),
    Many(String),
    /// In a macro: one or more tokens, none of which is a comma.
    Some(String),
    /// Kind, whether it is named, and the text of leaves and literals.
    Leaf(String, bool, String),
    Tree(String, Vec<P>),
}
/// A compiled pattern: one node, or neighbours in one block.
#[derive(Debug)]
pub struct Pattern { parts: Vec<P>, /// Words every matching file contains.
    pub words: Vec<String>,
    /// What the grammar takes it for, such as `call_expression`.
    pub kind: String }

pub type Bindings = Vec<(String, Span)>;
#[derive(Clone, Debug)]
pub struct Match { pub span: Span, pub bindings: Bindings }

/// Conditions on a match, sharing its named holes.
#[derive(Default)]
pub struct Query { pub find: Option<Pattern>, pub inside: Option<Pattern>, pub not_inside: Option<Pattern>, pub has: Option<Pattern>, pub not_has: Option<Pattern>, pub limits: Limits }

/// Replace holes by names every language accepts.
fn plug(p: &str) -> String {
    let (mut out, mut rest, mut before) = (String::new(), p, ' ');
    while let Some(i) = rest.find('$') {
        out.push_str(&rest[..i]);
        before = rest[..i].chars().last().unwrap_or(before);
        let dollars = rest[i..].bytes().take_while(|b| *b == b'$').count();
        let tail = &rest[i + dollars..];
        let n = tail.bytes().take_while(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'_').count();
        let ends = !tail[n..].starts_with(|c: char| c.is_alphanumeric() || c == '$');
        let fits = ends && !before.is_alphanumeric() && before != '_' && !tail[..n].starts_with(|c: char| c.is_ascii_digit());
        if fits && (dollars == 3 || dollars == 1 && n > 0) { out.push_str(if dollars == 3 { MANY } else { ONE }); out.push_str(&tail[..n]); } else { out.push_str(&rest[i..i + dollars + n]); }
        before = out.chars().last().unwrap_or(' ');
        rest = &tail[n..];
    }
    out + rest
}
fn hole(t: &str) -> Option<P> {
    let t = t.trim_end_matches(';').trim_end();
    let (many, n) = t.strip_prefix(MANY).map(|n| (true, n)).or_else(|| t.strip_prefix(ONE).map(|n| (false, n)))?;
    if !n.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_') { return None; }
    let n = if n == "_" { String::new() } else { n.to_string() };
    Some(if many { P::Many(n) } else { P::One(n) })
}
/// What can stand for `$$$` where a body must hold more than a name: a case,
/// a field, a method, an arm.
const FILLERS: [(&str, &str); 8] = [("case ", ":"), ("", "() {}"), ("fn ", "() {}"), ("", " => {}"), ("", ": 0,"), ("", ": _T,"), ("func ", "() {}"), ("", ": 0;")];
/// The text with one of them for every `$$$` alone in its body or line.
/// `inline` also takes one that stands beside others on its line, as in
/// `.a { $$$ color: red; $$$ }`.
fn filled(p: &str, (a, b): (&str, &str), inline: bool) -> Option<String> {
    let (mut out, mut at, mut any) = (String::new(), 0, false);
    while let Some(i) = p[at..].find(MANY).map(|i| i + at) {
        let end = i + MANY.len() + p[i + MANY.len()..].bytes().take_while(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'_').count();
        let line = |c: &char| *c == '\n' || !c.is_whitespace();
        let beside = || p[..i].chars().rev().find(|c| !c.is_whitespace()).is_none_or(|c| matches!(c, '{' | ';' | '}')) && p[end..].starts_with(char::is_whitespace) && p[end..].trim_start().starts_with(|c: char| c.is_alphanumeric() || matches!(c, '}' | '-' | '.' | '_'));
        let alone = inline && beside() || p[..i].chars().rev().find(line).is_none_or(|c| matches!(c, '{' | '\n')) && p[end..].chars().find(line).is_none_or(|c| matches!(c, '}' | '\n'));
        out.push_str(&p[at..i]);
        if alone { any = true; out.push_str(a); }
        out.push_str(&p[i..end]);
        if alone { out.push_str(b); }
        at = end;
    }
    any.then(|| out + &p[at..])
}
fn filler(t: &str) -> Option<P> {
    let i = t.find(MANY)?;
    let name: String = t[i + MANY.len()..].chars().take_while(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == '_').collect();
    let t = t.trim_end_matches([',', ';']);
    FILLERS.iter().any(|(a, b)| t.strip_prefix(a).and_then(|t| t.strip_prefix(MANY)).and_then(|t| t.strip_prefix(name.as_str())) == Some(b.trim_end_matches([',', ';']))).then(|| P::Many(if name == "_" { String::new() } else { name }))
}
fn separator(n: Node) -> bool { !n.is_named() && matches!(n.kind(), "," | ";" | "\n") }
fn comment(n: Node) -> bool { n.is_extra() || n.kind().ends_with("comment") }
fn whole(n: Node) -> bool { n.child_count() == 0 || n.kind().contains("string") && !n.kind().contains("template") || n.kind().contains("char_literal") || n.kind() == "regex" }
fn kids(n: Node) -> Vec<Node> {
    let mut c = n.walk();
    n.children(&mut c).filter(|k| !comment(*k) && (!separator(*k) || n.kind() == "token_tree") && (k.start_byte() != k.end_byte())).collect()
}
fn build(n: Node, src: &str, words: &mut Vec<String>) -> P {
    let t = text(n, src);
    if let Some(h) = hole(t).or_else(|| filler(t)) { return h; }
    if whole(n) {
        if t.len() > 1 && t.chars().all(|c| c.is_alphanumeric() || c == '_') && !words.iter().any(|w| w == t) { words.push(t.into()); }
        return P::Leaf(n.kind().into(), n.is_named(), t.into());
    }
    P::Tree(n.kind().into(), kids(n).into_iter().map(|k| match build(k, src, words) { P::One(x) if n.kind() == "token_tree" => P::Some(x), p => p }).collect())
}

impl Pattern {
    /// `frames` are pairs of text that turn a fragment into a file.
    pub fn compile(p: &str, frames: &[(&str, &str)], parse: &dyn Fn(&str) -> Option<Tree>) -> Result<Self> {
        let plain = plug(p.trim());
        if plain.is_empty() { return Err(Error::invalid("the pattern is empty")); }
        // A hole alone on its line may stand where a statement must end.
        let ended: String = plain.lines().map(|l| if hole(l.trim()).is_some() && !l.trim_end().ends_with(';') { format!("{l};\n") } else { format!("{l}\n") }).collect();
        // Where it can stand alone it is read so, whatever else it might be:
        // `switch (x) { }` in a class would be a method.
        let bodies: Vec<String> = [plain.clone(), ended.trim_end().to_string()].into_iter().chain(FILLERS.iter().filter_map(|f| filled(&plain, *f, false))).chain(FILLERS.iter().filter_map(|f| filled(&plain, *f, true))).collect();
        for (a, b) in frames {
            for body in &bodies {
                let src = format!("{a}{body}{b}");
                let Some(t) = parse(&src).filter(aperture_module_api::is_whole) else { continue };
                let (from, to) = (a.len(), a.len() + body.len());
                let mut n = t.root_node();
                let mut parts = loop {
                    let k: Vec<Node> = kids(n).into_iter().filter(|k| k.end_byte() > from && k.start_byte() < to).collect();
                    let own = n.start_byte() >= from && n.end_byte() <= to;
                    match k.as_slice() {
                        // `foo();` keeps its semicolon and so means a statement.
                        [x] if !own || x.byte_range() == n.byte_range() => n = *x,
                        _ if own && !k.is_empty() && n.parent().is_some() || k.is_empty() => break vec![n],
                        _ => break k,
                    }
                };
                if parts.len() > 1 { parts.retain(|x| x.is_named()); }
                let mut words = vec![];
                let kind = parts.first().map_or("", |n| n.kind()).to_string();
                let parts: Vec<P> = parts.into_iter().map(|n| build(n, &src, &mut words)).collect();
                if parts.iter().all(|p| matches!(p, P::One(_) | P::Many(_))) { return Err(Error::invalid("this pattern matches everything")); }
                return Ok(Pattern { parts, words, kind });
            }
        }
        Err(Error::invalid(format!("`{p}` is not valid code in this language, even as a fragment; write a complete expression, statement or definition, with $X for one part and $$$ for several")))
    }
    fn at<'t>(&self, n: Node<'t>, src: &str, b: &Bindings, steps: u32) -> Option<(Span, Bindings)> {
        let mut m = Matcher { src, b: b.clone(), left: steps };
        if let [p] = self.parts.as_slice() { return m.node(p, n).then(|| (span(n), m.b)); }
        // Neighbours: `n` is the block that holds them.
        let k = kids(n);
        (0..k.len()).find_map(|i| { m.b.clone_from(b); let e = m.run(&self.parts, &k[i..], true)?; (e > 0).then(|| (Span::new(k[i].start_byte(), k[i + e - 1].end_byte()), std::mem::take(&mut m.b))) })
    }
}

/// Types say nothing of what code does, so a pattern may leave them out.
fn omissible(n: Node) -> bool {
    matches!(n.kind(), "type_arguments" | "type_parameters" | "type_parameter_list" | "type_annotation" | "type_predicate_annotation" | "asserts_annotation" | "accessibility_modifier" | "visibility_modifier" | "function_modifiers" | "where_clause" | "optional_chain")
        || n.parent().is_some_and(|p| ["return_type", "result"].iter().chain(matches!(p.kind(), "let_declaration" | "var_spec" | "assignment" | "const_item" | "static_item").then_some(&"type")).any(|f| p.child_by_field_name(f).is_some_and(|x| x.id() == n.id())))
}
/// The kind of code that a pattern is, in words.
fn read(p: &Pattern) -> String { let k = p.kind.replace('_', " "); format!("{} {k}", if k.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" }) }
/// Why a pattern that makes sense found nothing: `files` have all of its
/// words, and `example` is a place in one of them.
pub fn nothing(p: &Pattern, files: usize, example: Option<&str>) -> String {
    let words = p.words.iter().map(|w| format!("`{w}`")).collect::<Vec<_>>().join(", ");
    match example {
        _ if p.words.is_empty() => format!("The pattern is valid and was read as {}; no code has that shape.", read(p)),
        None => format!("The pattern is valid, but no file that was searched contains {}{words}.", if p.words.len() > 1 { "all of " } else { "" }),
        Some(e) => format!("The pattern is valid and was read as {}. {files} file{} {words}, such as {e}, but no code there has this shape: write `$X` or `$$$` for parts that may differ.", read(p), if files == 1 { " contains" } else { "s contain" }),
    }
}

/// The same word or text. How a text is quoted says nothing, where both signs
/// mean the same; where they do not, the grammar tells them apart. And
/// `a.b` is meant to find `a?.b` as well, though not the other way round.
fn alike(p: &str, t: &str, n: Node) -> bool {
    let bare = |t: &str| -> Option<String> { let q = t.chars().next().filter(|c| matches!(c, '"' | '\''))?; Some(t.strip_prefix(q)?.strip_suffix(q)?.to_string()) };
    p == t || n.kind() == "string" && !t.starts_with("\"\"\"") && bare(p).is_some_and(|p| bare(t) == Some(p))
}
struct Matcher<'s> { src: &'s str, b: Bindings, left: u32 }
impl Matcher<'_> {
    fn bind(&mut self, name: &str, s: Span) -> bool {
        if name.is_empty() { return true; }
        let get = |s: Span| self.src.get(s.start as usize..s.end as usize).unwrap_or("");
        match self.b.iter().find(|b| b.0 == name) {
            // `a!` is `a`, known not to be null.
            Some((_, old)) => get(*old).trim_end_matches('!').split_whitespace().eq(get(s).trim_end_matches('!').split_whitespace()),
            None => { self.b.push((name.into(), s)); true }
        }
    }
    fn node(&mut self, p: &P, n: Node) -> bool {
        self.left = self.left.saturating_sub(1);
        if self.left == 0 { return false; }
        match p {
            P::One(x) => n.is_named() && self.bind(x, span(n)),
            P::Many(_) | P::Some(_) => false,
            // `f::<T>()` for `f()`.
            P::Leaf(k, ..) | P::Tree(k, _) if n.kind() == "generic_function" && k != "generic_function" => n.child_by_field_name("function").is_some_and(|f| self.node(p, f)),
            P::Leaf(_, false, t) if t == "." && n.kind() == "optional_chain" => true,
            P::Leaf(k, named, t) => n.is_named() == *named && n.kind() == k && alike(t, text(n, self.src), n),
            P::Tree(k, ps) => n.kind() == k && !whole(n) && self.run(ps, &kids(n), false).is_some() || self.declares(k, ps, n),
        }
    }
    /// `$X = f()` as a declaration. Grammars agree on what they call its parts.
    fn declares(&mut self, k: &str, ps: &[P], n: Node) -> bool {
        let [to, P::Leaf(_, false, sign), value] = ps else { return false };
        if sign != "=" || !k.contains("assignment") || !(n.kind().contains("declar") || n.kind().ends_with("_spec")) { return false; }
        let part = |names: &[&str]| names.iter().find_map(|x| n.child_by_field_name(x));
        let (Some(a), Some(b)) = (part(&["name", "pattern", "left"]), part(&["value", "right"])) else { return false };
        let mark = self.b.len();
        let ok = self.node(to, a) && self.node(value, b);
        if !ok { self.b.truncate(mark); }
        ok
    }
    /// Match all of `ps` from the start of `ns`; how many nodes that took.
    /// Unless `open`, nothing but unnamed nodes may be left over.
    fn run(&mut self, ps: &[P], ns: &[Node], open: bool) -> Option<usize> {
        let Some((p, rest)) = ps.split_first() else { return (open || ns.iter().all(|n| !n.is_named() || omissible(*n))).then_some(0) };
        let mark = self.b.len();
        if let P::Some(x) = p {
            let most = ns.iter().take_while(|n| !separator(**n)).count();
            for i in 1..=most {
                self.left = self.left.saturating_sub(1);
                if self.left == 0 { return None; }
                if self.bind(x, Span::new(ns[0].start_byte(), ns[i - 1].end_byte())) && let Some(e) = self.run(rest, &ns[i..], open) { return Some(i + e); }
                self.b.truncate(mark);
            }
            return None;
        }
        // `f!(a, $$$)` finds `f!(a)` as well.
        if let (P::Leaf(_, false, t), Some(P::Many(x))) = (p, rest.first()) && t == "," && ns.first().is_some_and(|n| !separator(*n)) {
            let at = ns[0].start_byte();
            if self.bind(x, Span::new(at, at)) && let Some(e) = self.run(&rest[1..], ns, open) { return Some(e); }
            self.b.truncate(mark);
        }
        if let P::Many(x) = p {
            // As few as possible, except that a last one takes everything.
            for i in if rest.is_empty() { ns.len()..=ns.len() } else { 0..=ns.len() } {
                self.left = self.left.saturating_sub(1);
                if self.left == 0 { return None; }
                // Brackets and keywords belong to the pattern, not to a hole.
                if i > 0 && !rest.is_empty() && !ns[i - 1].is_named() && matches!(ns[i - 1].kind(), ")" | "]" | "}" | "{") { break; }
                let taken = i;
                let named: Vec<&Node> = ns[..taken].iter().filter(|n| n.is_named()).collect();
                let s = match (named.first(), named.last()) { (Some(a), Some(b)) => Span::new(a.start_byte(), b.end_byte()), _ => { let at = ns.first().map_or(0, |n| n.start_byte()); Span::new(at, at) } };
                if self.bind(x, s) && let Some(e) = self.run(rest, &ns[i..], open) { return Some(i + e); }
                self.b.truncate(mark);
            }
            return None;
        }
        for (i, n) in ns.iter().enumerate() {
            if self.node(p, *n) && let Some(e) = self.run(rest, &ns[i + 1..], open) { return Some(i + 1 + e); }
            self.b.truncate(mark);
            // Only words the pattern did not mention may be passed over.
            if n.is_named() && !omissible(*n) || open { return None; }
        }
        None
    }
}

/// Where a word stands, also where two of them overlap.
fn places(src: &str, w: &str) -> Vec<usize> {
    let (mut out, mut i) = (vec![], 0);
    let step = w.chars().next().map_or(1, char::len_utf8);
    while let Some(k) = src.get(i..).and_then(|s| s.find(w)) { out.push(i + k); i += k + step; }
    out
}
fn below(p: &Pattern, n: Node, src: &str, b: &Bindings, steps: u32) -> bool {
    let mut c = n.walk();
    let mut depth = 0;
    loop {
        if (depth > 0 || p.parts.len() > 1) && p.at(c.node(), src, b, steps).is_some() { return true; }
        if c.goto_first_child() { depth += 1; continue; }
        loop {
            if depth == 0 { return false; }
            if c.goto_next_sibling() { break; }
            c.goto_parent();
            depth -= 1;
        }
    }
}
impl Query {
    pub fn words(&self) -> impl Iterator<Item = &String> { [&self.find, &self.inside, &self.has].into_iter().flatten().flat_map(|p| &p.words) }
    /// Every match in a file, in reading order, outer before inner.
    /// `inner` parses what the grammar left as tokens: given the text of a
    /// node it returns a file, its tree, and where the text starts in it.
    pub fn find(&self, src: &str, tree: &Tree, opaque: &str, inner: &dyn Fn(&str) -> Option<(String, Tree, usize)>) -> Vec<Match> {
        let mut out = self.look(src, tree, opaque, inner, 4);
        out.sort_by_key(|m| (m.span.start, std::cmp::Reverse(m.span.end)));
        out.dedup_by_key(|m| m.span);
        out
    }
    fn look(&self, src: &str, tree: &Tree, opaque: &str, inner: &dyn Fn(&str) -> Option<(String, Tree, usize)>, depth: u32) -> Vec<Match> {
        let Some(find) = &self.find else { return vec![] };
        let (steps, nesting) = (self.limits.of(&STEPS) as u32, self.limits.size(&NESTING));
        let (mut out, mut up): (Vec<Match>, Vec<Node>) = (vec![], vec![]);
        // Every match has all the words of the pattern in it: what lies between
        // two places of the rarest one need not be looked at.
        let rare = find.words.iter().map(|w| (w.len(), places(src, w))).min_by_key(|w| w.1.len());
        let empty = |n: Node| rare.as_ref().is_some_and(|(len, at)| at.get(at.partition_point(|i| *i < n.start_byte())).is_none_or(|i| i + len > n.end_byte()));
        let mut c = tree.walk();
        loop {
            let n = c.node();
            if empty(n) {
                while !c.goto_next_sibling() { if !c.goto_parent() { return out; } up.pop(); }
                continue;
            }
            if let Some((s, b)) = find.at(n, src, &vec![], steps) {
                let within = |p: &Pattern| up.iter().rev().any(|a| p.at(*a, src, &b, steps).is_some());
                if self.inside.as_ref().is_none_or(within) && !self.not_inside.as_ref().is_some_and(within)
                    && self.has.as_ref().is_none_or(|p| below(p, n, src, &b, steps)) && !self.not_has.as_ref().is_some_and(|p| below(p, n, src, &b, steps)) { out.push(Match { span: s, bindings: b }); }
            }
            if depth > 0 && n.kind() == opaque && n.is_named() && let Some(body) = src.get(n.start_byte() + 1..n.end_byte().saturating_sub(1)) && self.words().all(|w| body.contains(w.as_str())) && let Some((s, t, at)) = inner(body) {
                // Only what lies in the text itself, not in its frame.
                let (from, to, here) = (at as u32, (at + body.len()) as u32, n.start_byte() as u32 + 1);
                let back = |s: Span| Span { start: s.start - from + here, end: s.end - from + here };
                let own = |s: &Span| s.start >= from && s.end <= to;
                out.extend(self.look(&s, &t, opaque, inner, depth - 1).into_iter().filter(|m| own(&m.span) && m.bindings.iter().all(|b| own(&b.1))).map(|m| Match { span: back(m.span), bindings: m.bindings.into_iter().map(|(k, s)| (k, back(s))).collect() }));
                while !c.goto_next_sibling() { if !c.goto_parent() { return out; } up.pop(); }
                continue;
            }
            if up.len() < nesting && c.goto_first_child() { up.push(n); continue; }
            while !c.goto_next_sibling() { if !c.goto_parent() { return out; } up.pop(); }
        }
    }
}
