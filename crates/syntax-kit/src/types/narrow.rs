//! What a condition says of the variables in it, for the code that runs only
//! if it holds: `if (x instanceof A) x.open()`. TypeScript and Python.

use super::*;

/// Something that holds of a variable within a span.
pub(super) struct Known { within: Span, of: String }
type Told = Vec<(String, String)>;

const EXITS: &[&str] = &["return_statement", "throw_statement", "raise_statement", "continue_statement", "break_statement"];
/// Does nothing that follows run after this?
fn leaves(n: Node) -> bool {
    if EXITS.contains(&n.kind()) { return true; }
    matches!(n.kind(), "statement_block" | "block") && children(n).filter(|c| !c.kind().ends_with("comment")).last().is_some_and(leaves)
}
fn quoted<'s>(n: Node, src: &'s str) -> Option<&'s str> {
    (n.kind() == "string").then(|| text(n, src).trim_matches(['"', '\''])).filter(|s| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ':' | '/' | '.')))
}

impl Reader {
    /// The innermost thing known of a variable, unless it is assigned since.
    pub(super) fn known(&self, name: &str, at: u32, seen: &Seen) -> Option<&str> {
        let k = self.narrow.get(name)?.iter().rev().find(|k| k.within.start <= at && at < k.within.end)?;
        let of = smallest(seen, name, at);
        let same = of.is_none_or(|s| s.start <= k.within.start);
        let since = self.by.get(name).is_some_and(|v| v.iter().any(|t| t.at >= k.within.start && t.at <= at && of.is_none_or(|s| s == t.scope)));
        (same && !since).then_some(&k.of)
    }
    fn know(&mut self, told: Told, within: Span) { for (name, of) in told { self.narrow.entry(name).or_default().push(Known { within, of }); } }
    /// What follows from a condition that holds, or does not.
    fn told(&self, c: Node, holds: bool, src: &str, seen: &Seen, depth: u8) -> Told {
        if depth > 12 { return vec![]; }
        let next = |n: Option<Node>, holds| n.map_or(vec![], |n| self.told(n, holds, src, seen, depth + 1));
        let field = |f: &str| c.child_by_field_name(f);
        let name = |n: Option<Node>| n.filter(|n| n.kind() == "identifier").map(|n| text(n, src).to_string());
        let base = |n: &str| self.holds(n, c.start_byte() as u32, seen);
        let with = |n: String, by: String| { let of = format!("{}{}{by};", base(&n)?, if holds { '&' } else { '\\' }); (of.len() <= self.long).then_some(vec![(n, of)]) };
        let a = |n: Option<String>, t: Option<Node>| {
            let (n, t) = (n?, t?);
            let t = if t.kind() == "tuple" { children(t).map(|t| self.typed(text(t, src))).collect::<Option<Vec<_>>>()?.join("|") } else { self.typed(text(t, src))? };
            if holds { Some(vec![(n, format!(":{t}"))]) } else { with(n, format!(":{t}")) }
        };
        let first = |i: u32| field("arguments").and_then(|a| a.named_child(i));
        match c.kind() {
            "parenthesized_expression" => next(c.named_child(0), holds),
            "unary_expression" if field("operator").is_some_and(|o| o.kind() == "!") => next(field("argument"), !holds),
            "not_operator" => next(field("argument"), !holds),
            "binary_expression" | "boolean_operator" => {
                let (left, right) = (field("left"), field("right"));
                match field("operator").map_or("", |o| o.kind()) {
                    "&&" | "and" if holds => { let mut v = next(left, true); v.extend(next(right, true)); v }
                    "||" | "or" if !holds => { let mut v = next(left, false); v.extend(next(right, false)); v }
                    "instanceof" => a(name(left), right.filter(|r| matches!(r.kind(), "identifier" | "member_expression"))).unwrap_or_default(),
                    o @ ("===" | "==" | "!==" | "!=") => {
                        let is = holds != o.starts_with('!');
                        let Some(l) = left.filter(|l| l.kind() == "member_expression") else { return vec![] };
                        let (Some(n), Some(part), Some(tag)) = (name(l.child_by_field_name("object")), l.child_by_field_name("property"), right.and_then(|r| quoted(r, src))) else { return vec![] };
                        base(&n).map(|b| format!("{b}{}.{}~{tag};", if is { '&' } else { '\\' }, text(part, src))).filter(|b| b.len() <= self.long).map(|b| (n, b)).into_iter().collect()
                    }
                    "in" => name(right).zip(left.and_then(|l| quoted(l, src))).and_then(|(n, part)| with(n, format!(".{part}"))).unwrap_or_default(),
                    _ => vec![],
                }
            }
            "call" if field("function").is_some_and(|f| text(f, src) == "isinstance") => a(name(first(0)), first(1)).unwrap_or_default(),
            // `isBox(x)`, where that says `x is Box`.
            "call_expression" if holds => {
                let Some(f) = field("function").filter(|f| f.kind() == "identifier" && text(*f, src).starts_with("is")) else { return vec![] };
                name(first(0)).map(|n| { let of = format!("{}&!{};", base(&n).unwrap_or("?".into()), text(f, src)); (n, of) }).into_iter().collect()
            }
            _ => vec![],
        }
    }
    pub(super) fn conditions(&mut self, at: Path, n: Node, src: &str, seen: &Seen) {
        let field = |f: &str| n.child_by_field_name(f);
        let span = crate::span;
        match n.kind() {
            "if_statement" | "elif_clause" | "while_statement" | "ternary_expression" => {
                let Some(c) = field("condition") else { return };
                let Some(then) = field("consequence").or_else(|| field("body")) else { return };
                let yes = self.told(c, true, src, seen, 0);
                let no = self.told(c, false, src, seen, 0);
                self.know(yes, span(then));
                if no.is_empty() || n.kind() == "while_statement" { return; }
                let mut w = n.walk();
                let mut other: Vec<Span> = n.children_by_field_name("alternative", &mut w).map(span).collect();
                if n.kind() == "elif_clause" { let mut x = n.next_named_sibling(); while let Some(s) = x { other.push(span(s)); x = s.next_named_sibling(); } }
                // `if (!(x instanceof A)) return;`
                if other.is_empty() && leaves(then) && let Some(p) = at.parent(n) { other.push(Span { start: n.end_byte() as u32, end: p.end_byte() as u32 }); }
                for s in other { self.know(no.clone(), s); }
            }
            // `a if isinstance(a, A) else b`.
            "conditional_expression" => if let (Some(a), Some(c), Some(b)) = (n.named_child(0), n.named_child(1), n.named_child(2)) {
                let (yes, no) = (self.told(c, true, src, seen, 0), self.told(c, false, src, seen, 0));
                self.know(yes, span(a));
                self.know(no, span(b));
            },
            "binary_expression" | "boolean_operator" => {
                let (Some(left), Some(right), Some(o)) = (field("left"), field("right"), field("operator")) else { return };
                let holds = match o.kind() { "&&" | "and" => true, "||" | "or" => false, _ => return };
                let told = self.told(left, holds, src, seen, 0);
                self.know(told, span(right));
            }
            // `switch (x.kind) { case "a": … }`, also for several in a row.
            "switch_case" => {
                let Some(of) = crate::ancestor(at, n, &["switch_statement"]).and_then(|s| s.child_by_field_name("value")).and_then(|v| v.named_child(0)).filter(|v| v.kind() == "member_expression") else { return };
                let (Some(x), Some(part)) = (of.child_by_field_name("object").filter(|o| o.kind() == "identifier"), of.child_by_field_name("property")) else { return };
                let mut tags = vec![];
                let mut c = Some(n);
                while let Some(s) = c.filter(|s| s.kind() == "switch_case") {
                    if s != n && s.named_child_count() > 1 { if s.named_children(&mut s.walk()).last().is_some_and(leaves) { break; } else { return; } }
                    let Some(tag) = s.child_by_field_name("value").and_then(|v| quoted(v, src)) else { return };
                    tags.push(tag);
                    c = s.prev_named_sibling();
                }
                let Some(base) = self.holds(text(x, src), n.start_byte() as u32, seen) else { return };
                let by = format!("{base}&.{}~{};", text(part, src), tags.join("|"));
                if by.len() <= self.long { self.know(vec![(text(x, src).into(), by)], span(n)); }
            }
            // `match x: case Cup(): …`.
            "case_clause" => {
                let Some(x) = crate::ancestor(at, n, &["match_statement"]).and_then(|s| s.child_by_field_name("subject")).filter(|x| x.kind() == "identifier") else { return };
                let Some(p) = children(n).find(|c| c.kind() == "case_pattern").and_then(|p| p.named_child(0)) else { return };
                if let Some(t) = self.class_pattern(p, src) { self.know(vec![(text(x, src).into(), t)], span(n)); }
            }
            _ => {}
        }
    }
    /// `Cup()` or `Cup() as c`.
    pub(super) fn class_pattern(&self, p: Node, src: &str) -> Option<String> {
        match p.kind() {
            "class_pattern" => Some(format!(":{}", self.typed(text(p.named_child(0)?, src))?)),
            "as_pattern" | "case_pattern" => self.class_pattern(p.named_child(0)?, src),
            _ => None,
        }
    }
    /// The type that the code around wants something to have: that of the
    /// variable it is kept in, the argument it is, the part of an object.
    pub(super) fn wanted(&self, at: Path, n: Node, src: &str, seen: &Seen, depth: u8) -> Option<String> {
        if depth > 12 { return None; }
        let p = at.parent(n)?;
        let field = |f: &str| p.child_by_field_name(f);
        let stated = |t: Node| self.typed(text(t, src)).map(|t| format!(":{t}"));
        let up = || self.wanted(at, p, src, seen, depth + 1);
        let of = match p.kind() {
            "parenthesized_expression" | "ternary_expression" | "binary_expression" => up(),
            "as_expression" | "satisfies_expression" => { let t = part(p, "").filter(|t| *t != n)?; if text(t, src) == "const" { None } else { stated(t) } }
            "variable_declarator" | "public_field_definition" | "required_parameter" | "optional_parameter" => stated(field("type")?),
            "assignment_expression" => self.read(field("left").filter(|l| *l != n)?, src, seen, 0),
            "array" => up().map(|t| format!("{t}[]")),
            "pair" => { let key = field("key").filter(|k| *k != n && k.kind() == "property_identifier")?; self.wanted(at, at.parent(p)?, src, seen, depth + 1).map(|t| format!("{t}.{}", text(key, src))) }
            "arguments" => {
                let c = at.parent(p)?;
                let f = c.child_by_field_name("function").or_else(|| c.child_by_field_name("constructor"))?;
                let i = children(p).filter(|c| !c.kind().ends_with("comment")).position(|c| c == n)?;
                self.read(f, src, seen, 0).map(|f| format!("{f}%{i}"))
            }
            "jsx_expression" => { let a = at.parent(p).filter(|a| a.kind() == "jsx_attribute")?; self.component(at.parent(a)?, src, seen).map(|c| format!("{c}.{}", a.named_child(0).map_or("", |k| text(k, src)))) }
            "return_statement" => self.result(at, crate::ancestor(at, p, self.y.functions)?, src, seen, depth),
            "arrow_function" if field("body") == Some(n) => self.result(at, p, src, seen, depth),
            _ => None,
        };
        of.and_then(|t| self.short(t))
    }
    /// What a function has to give back.
    fn result(&self, at: Path, f: Node, src: &str, seen: &Seen, depth: u8) -> Option<String> {
        match f.child_by_field_name(self.y.result) {
            Some(t) => self.typed(text(t, src)).map(|t| format!(":{t}?")),
            None if self.y.literals.contains(&f.kind()) => self.wanted(at, f, src, seen, depth + 1).map(|t| format!("{t}()?")),
            None => None,
        }
    }
    /// The first argument of what `<Button …>` names.
    pub(super) fn component(&self, tag: Node, src: &str, seen: &Seen) -> Option<String> {
        let name = tag.child_by_field_name("name")?;
        if text(name, src).starts_with(|c: char| c.is_lowercase()) && name.kind() == "identifier" { return None; }
        self.read(name, src, seen, 0).map(|c| format!("{c}%0"))
    }
}
