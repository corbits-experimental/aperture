//! What a name holds, as far as one file tells, written so that it means the
//! same in the whole file: local variables are replaced by what they hold.
//! Who has all files can find out which type that is.
//!
//! `:T`       something of the type `T`, as `written` spells types
//! `a.b`      a part; `a::b` the same through a path
//! `f()`      what a call gives back; `f(=x)` if it was handed a function
//!            that gives back `x`; `f<T>()` if it was made for `T`
//! `x[]`      an element, `x[*]` the one at an index or a key, `x[1]` the
//!            second of several in a row
//! `x?`       what is in it once it is waited for or did not fail
//! `f@0#1`    the second thing given to the function that `f` takes first

mod written;
pub use written::Dialect;

use crate::{Path, children, text};
use aperture_model::*;
use aperture_module_api::tree_sitter::Node;
use rustc_hash::FxHashMap;
use std::cell::RefCell;
use written::{Around, generics, pieces, written};

/// How a pattern takes something apart.
#[derive(Clone, Copy, PartialEq)]
pub enum Pat {
    /// Stands for its last part: `mut x`, `&x`, `x = 1`; by field if named.
    Same(&'static str),
    /// `(a, b)`, `[a, b]`.
    Row,
    /// `{ a, b: c }`: the fields of a named part and of what it binds.
    Parts(&'static str, &'static str),
    /// `Some(x)`, `Store { db }`: with the field of the type.
    Of(&'static str),
}

/// Where a grammar says such things; fields by their names, "" for the last
/// child and "0" for the first.
#[derive(Default)]
pub struct Types {
    pub dialect: Dialect,
    /// `(kind, name, type, value)`: variables, fields, parameters,
    /// assignments, conditions that bind.
    pub holds: &'static [(&'static str, &'static str, &'static str, &'static str)],
    /// `(kind, name, list)`: loops.
    pub each: &'static [(&'static str, &'static str, &'static str)],
    /// `(kind, pattern, kind around, its value)`: the arms of a choice.
    pub arms: &'static [(&'static str, &'static str, &'static str, &'static str)],
    pub patterns: &'static [(&'static str, Pat)],
    /// Patterns and calls that hand on the one thing they are given.
    pub hands_on: &'static [&'static str],
    /// What makes an object of a type, or says that something is of one:
    /// `(kind, type)`.
    pub makes: &'static [(&'static str, &'static str)],
    /// `(kind, object, name)`.
    pub members: &'static [(&'static str, &'static str, &'static str)],
    /// `(kind, callee, arguments)`.
    pub calls: &'static [(&'static str, &'static str, &'static str)],
    /// `(kind, object)`: `x[i]`.
    pub elements: &'static [(&'static str, &'static str)],
    /// Lists written out.
    pub lists: &'static [&'static str],
    /// Objects written out, and types of such objects.
    pub objects: &'static [&'static str],
    /// `await x`, `x?`.
    pub settles: &'static [&'static str],
    /// `(kind, part that counts)`: `a ? b : c`, `{ …; b }`.
    pub choices: &'static [(&'static str, &'static str)],
    /// Functions, and where they say what they give back.
    pub functions: &'static [&'static str],
    pub result: &'static str,
    pub returns: &'static str,
    /// Functions without a name of their own.
    pub literals: &'static [&'static str],
    /// `(kind, value)`: other names for types.
    pub aliases: &'static [(&'static str, &'static str)],
    /// Types that are only a row of others: `struct Id(u64)`.
    pub rows: &'static [&'static str],
    /// Where `T: Store` stands.
    pub generics: &'static [&'static str],
    /// Types that anything may be of.
    pub untold: &'static [&'static str],
    /// Nodes that stand for their last part: `(x)`, `&x`.
    pub same: &'static [&'static str],
    /// The same for their first one, unless only the last says something.
    pub first: &'static [&'static str],
    /// What marks a parameter that is a field as well.
    pub fields: &'static [&'static str],
    /// `(kind, kind around, name, type)`: branches in which something is known
    /// to be of a type.
    pub cases: &'static [(&'static str, &'static str, &'static str, &'static str)],
    /// Functions that are given a type and make one of it.
    pub given_types: &'static [&'static str],
    /// Functions that say what a method of their first argument would:
    /// `Object.values(x)` is `x.values()`; "" for the argument itself.
    pub turns: &'static [(&'static str, &'static str)],
    /// Functions of a type that make one of it, if it does not say so itself.
    pub gives: &'static [&'static str],
    /// The object a method runs on.
    pub this: &'static [&'static str],
    /// Functions that bring in a module: what is bound to one is an import,
    /// and is looked up as such.
    pub modules: &'static [&'static str],
}
/// Nobody reads longer ones, and chains of calls make them grow.
pub(crate) const LONG: Limit = Limit::new("type_bytes", 240, "Length of an expression whose type is worked out; for a longer one it stays unknown.").within(20, 10_000).indexed();

/// The parts of `[a, , b]`, each with its position.
fn row(p: Node) -> Vec<(usize, Node)> {
    let mut i = 0;
    let mut v = vec![];
    for x in (0..p.child_count()).filter_map(|i| p.child(i)) { if x.kind() == "," { i += 1; } else if x.is_named() && !x.kind().ends_with("comment") { v.push((i, x)); } }
    v
}
pub struct Typing { at: u32, scope: Span, of: Option<String>, /// Bound where no definition is, as by a loop at the top of a file.
    loose: bool }
struct Generic { name: String, end: u32, bound: Option<String> }
struct Said { of: u32, name: String, holds: String, stated: bool }
pub(crate) type Seen = FxHashMap<String, Vec<Span>>;

/// Reads along while a file is walked.
pub(crate) struct Reader {
    y: Types,
    by: FxHashMap<String, Vec<Typing>>,
    /// The functions around, with their definition if they have one.
    around: Vec<(Option<u32>, u32)>,
    generics: Vec<Generic>,
    out: Vec<Said>,
    at: FxHashMap<(u32, String), usize>,
    long: usize,
    /// The definition that the walk is in.
    now: Option<u32>,
    /// Names of a function that is read before it is walked.
    ahead: RefCell<Vec<(String, Option<String>)>>,
}
fn part<'t>(n: Node<'t>, field: &str) -> Option<Node<'t>> {
    match field { "" => n.named_child(n.named_child_count().checked_sub(1)? as u32), "0" => n.named_child(0), f => n.child_by_field_name(f) }
}
/// `let f = |x| …;`: the variable is the definition.
fn plain(t: &str) -> bool { !t.is_empty() && t.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$') }

impl Reader {
    pub fn new(y: Types, long: usize) -> Self {
        Reader { y, long, by: Default::default(), around: vec![], generics: vec![], out: vec![], at: Default::default(), now: None, ahead: Default::default() }
    }
    fn typed(&self, t: &str) -> Option<String> { self.of_type(t, true) }
    fn of_type(&self, t: &str, bounds: bool) -> Option<String> {
        let any = |n: &str| self.generics.iter().rev().find(|g| g.name == n).map(|g| g.bound.as_ref().filter(|_| bounds).and_then(|b| self.of_type(b, false)));
        written(t, &Around { dialect: self.y.dialect, def: self.now, any: &any, untold: self.y.untold })
    }
    /// `def` is the definition that this node made, `within` the one around;
    /// `locals` are the names that it binds.
    pub fn visit(&mut self, at: Path, n: Node, src: &str, def: Option<u32>, within: Option<u32>, defs: &[DefFact], locals: &[crate::Local], seen: &Seen) {
        if !n.is_named() { return; }
        let (kind, start, end) = (n.kind(), n.start_byte() as u32, n.end_byte() as u32);
        while self.around.last().is_some_and(|a| a.1 <= start) { self.around.pop(); }
        while self.generics.last().is_some_and(|g| g.end <= start) { self.generics.pop(); }
        self.now = def.or(within);
        // Definitions read their own types at once, so they look ahead; for
        // anything else it is early enough when the walk gets there.
        // `func (q *Queue[T]) Peek() T` names what its type is made for.
        if self.y.dialect == Dialect::Go && kind == "method_declaration" && let Some(r) = n.child_by_field_name("receiver") {
            let end = n.end_byte() as u32;
            for name in text(r, src).split_once('[').and_then(|x| x.1.split_once(']')).into_iter().flat_map(|x| x.0.split(',')).map(str::trim).filter(|x| plain(x)) { self.generics.push(Generic { name: name.into(), end, bound: None }); }
        }
        if self.y.generics.contains(&kind) { if let Some(p) = at.parent(n) { self.generic_names(n, src, p.end_byte() as u32); } }
        else if def.is_some() || self.y.functions.contains(&kind) || self.y.aliases.iter().any(|a| a.0 == kind) {
            for c in children(n).filter(|c| self.y.generics.contains(&c.kind())) { self.generic_names(c, src, end); }
        }
        if self.y.functions.contains(&kind) { self.function(at, n, src, def, within, defs, seen); }
        let around = self.around.last().and_then(|a| a.0);
        if kind == self.y.returns && let (Some(d), Some(v)) = (around, n.named_child(0)) { let of = self.read(v, src, seen, 0); self.keep(Some(d), String::new(), of, false); }
        // `(x) => x.name`: the body is what it gives back.
        if let Some(p) = at.parent(n).filter(|p| self.y.functions.contains(&p.kind())) && let Some(d) = around && p.child_by_field_name("body") == Some(n) && !kind.ends_with("block") {
            let of = self.read(n, src, seen, 0);
            self.keep(Some(d), String::new(), of, false);
        }
        if let Some((_, value)) = self.y.aliases.iter().find(|a| a.0 == kind) && let (Some(d), Some(v)) = (def, n.child_by_field_name(value)) {
            let own = format!("{{{d}}}");
            let of = self.typed(text(v, src)).map(|t| pieces(&t, '|').into_iter().filter(|p| *p != own).collect::<Vec<_>>().join("|")).filter(|t| !t.is_empty());
            self.keep(def, String::new(), of.map(|t| format!(":{t}")), true);
        }
        if self.y.rows.contains(&kind) && let Some(d) = self.now {
            let types: Vec<Node> = children(n).filter(|c| !matches!(c.kind(), "visibility_modifier" | "attribute_item" | "line_comment" | "block_comment")).collect();
            for (i, c) in types.into_iter().enumerate() { let of = self.typed(text(c, src)).map(|t| format!(":{t}")); self.keep(Some(d), i.to_string(), of, true); }
        }
        let to = To { at: start, parent: match def { Some(d) => defs[d as usize].parent, None => within }, within, locals, seen, scope: None, defs, stated: false, weak: false };
        if let Some((_, left, right)) = self.y.each.iter().find(|h| h.0 == kind).copied() && let (Some(p), Some(v)) = (part(n, left), part(n, right)) {
            let of = self.read(v, src, seen, 0).map(|v| format!("{v}[]"));
            // `[x.name for x in list]`: the name is used before it is made.
            let to = To { at: if self.y.dialect == Dialect::Python && kind != "for_statement" { at.parent(n).map_or(start, |p| p.start_byte() as u32) } else { start }, ..to };
            // `for i, x := range list`, `for (const k in list)`.
            if self.y.dialect == Dialect::Go { if let Some(x) = p.named_child(1) { self.bind(x, src, of, &to, 0); } }
            else if self.y.dialect != Dialect::TypeScript || n.child_by_field_name("operator").is_some_and(|o| text(o, src) == "of") { self.bind(p, src, of, &to, 0); }
        }
        if let Some((_, outer, name, ty)) = self.y.cases.iter().find(|h| h.0 == kind).copied() && let Some(name) = at.parent(n).filter(|p| p.kind() == outer).and_then(|p| p.child_by_field_name(name)) {
            let mut c = n.walk();
            let types: Vec<Node> = n.children_by_field_name(ty, &mut c).filter(|t| t.is_named()).collect();
            let of = if let [t] = types[..] { self.typed(text(t, src)).map(|t| format!(":{t}")) } else { None };
            for x in if name.kind().ends_with("_list") { children(name).collect() } else { vec![name] } { self.bind(x, src, of.clone(), &to, 0); }
        }
        if let Some((_, pattern, outer, value)) = self.y.arms.iter().find(|h| h.0 == kind).copied() && let Some(p) = part(n, pattern) {
            let v = crate::ancestor(at, n, &[outer]).and_then(|o| part(o, value));
            let of = v.and_then(|v| self.read(v, src, seen, 0));
            self.bind(p, src, of, &to, 0);
        }
        if self.y.objects.contains(&kind) { return; }
        // A part of an object by the name of what it holds.
        if kind == "shorthand_property_identifier" { if let Some(d) = def { let of = self.read(n, src, seen, 0); self.keep(defs[d as usize].parent, text(n, src).into(), of, false); } return; }
        let Some((_, name, ty, value)) = self.y.holds.iter().find(|h| h.0 == kind).copied() else { return };
        let Some(target) = part(n, if name.is_empty() { "0" } else { name }) else { return };
        // The name of a part is no variable, though one may be called the same.
        let part_of = matches!(kind, "pair" | "public_field_definition" | "field_definition" | "property_signature" | "field_declaration");
        if part_of && def.is_none() { return; }
        let stated = n.child_by_field_name(ty).and_then(|t| self.typed(text(t, src))).map(|t| format!(":{t}"));
        let to = To { stated: stated.is_some(), ..to };
        // `constructor(private x: T)` makes a field too.
        if kind.ends_with("_parameter") && (0..n.child_count()).filter_map(|i| n.child(i)).any(|c| self.y.fields.contains(&c.kind())) {
            let mut c = within;
            while let Some(d) = c.filter(|d| !defs[*d as usize].kind.is_type()) { c = defs[d as usize].parent; }
            if c.is_some() { self.keep(c, text(target, src).into(), stated.clone(), true); }
        }
        // `a, b int`: the names stand beside one another.
        if self.y.dialect == Dialect::Go && !name.is_empty() && matches!(kind, "parameter_declaration" | "field_declaration" | "var_spec") {
            let mut c = n.walk();
            let names: Vec<Node> = n.children_by_field_name(name, &mut c).collect();
            if names.len() > 1 { for t in names { self.bind(t, src, stated.clone(), &to, 0); } return; }
        }
        let v = if value.is_empty() { None } else { part(n, value).filter(|v| *v != target) };
        if part_of && self.y.dialect != Dialect::Go {
            let of = stated.clone().or_else(|| v.and_then(|v| self.read(v, src, seen, 0)));
            return self.keep(to.parent, text(target, src).trim_matches(['"', '\'']).into(), of, stated.is_some());
        }
        let list = |x: Node| matches!(x.kind(), "expression_list" | "pattern_list");
        if list(target) && let Some(v) = v {
            let all: Vec<Node> = children(target).collect();
            let single = if v.kind() == "expression_list" && v.named_child_count() == 1 { v.named_child(0) } else { (!list(v)).then_some(v) };
            let whole = single.and_then(|s| self.read(s, src, seen, 0));
            for (i, t) in all.iter().enumerate() {
                let of = match single {
                    // `x, ok := m[k]` is one thing and a word on it.
                    Some(s) if self.y.dialect == Dialect::Go && !self.y.calls.iter().any(|c| c.0 == s.kind()) => whole.clone().filter(|_| i == 0),
                    Some(_) if all.len() == 1 => whole.clone(),
                    Some(_) => whole.as_ref().map(|w| format!("{w}[{i}]")),
                    None => v.named_child(i as u32).and_then(|v| self.read(v, src, seen, 0)),
                };
                self.bind(*t, src, of, &to, 0);
            }
            return;
        }
        if stated.is_none() && v.is_some_and(|v| self.module(v, src)) { return; }
        let to = To { weak: stated.is_none() && v.is_none(), ..to };
        let of = stated.or_else(|| v.and_then(|v| self.read(v, src, seen, 0)));
        self.bind(target, src, of, &to, 0);
    }
    fn generic_names(&mut self, n: Node, src: &str, end: u32) {
        for (name, bound) in generics(text(n, src)) {
            match self.generics.iter_mut().find(|g| g.name == name && g.end == end) { Some(g) => g.bound = g.bound.take().or(bound), None => self.generics.push(Generic { name, end, bound }) }
        }
    }
    fn function(&mut self, at: Path, n: Node, src: &str, def: Option<u32>, within: Option<u32>, defs: &[DefFact], seen: &Seen) {
        let own = def.or_else(|| within.filter(|d| at.parent(n).is_some_and(|p| self.y.holds.iter().any(|h| h.0 == p.kind()) && { let d = &defs[*d as usize]; d.span.end >= p.end_byte() as u32 && d.name_span.start >= p.start_byte() as u32 })));
        self.around.push((own, n.end_byte() as u32));
        if let (Some(d), Some(t)) = (own, n.child_by_field_name(self.y.result)) {
            self.now = own;
            // A bound says what may be done with it, not which one comes back.
            let of = self.of_type(text(t, src), true).map(|t| format!(":{t}"));
            self.keep(Some(d), String::new(), of, true);
        }
        let taken = parameters(n);
        if let Some(d) = own {
            for (i, p) in taken.iter().enumerate() {
                let Some(t) = p.child_by_field_name("type").and_then(|t| self.typed(text(t, src))) else { continue };
                if t.contains("fn(") || t.starts_with(char::is_uppercase) { self.keep(Some(d), format!("@{i}"), Some(format!(":{t}")), true); }
            }
        }
        // What a function gets that is handed to another one.
        if self.y.literals.contains(&n.kind()) && let Some(base) = self.handed(at, n, src, seen) {
            let to = To { at: n.start_byte() as u32, parent: None, within, locals: &[], seen, scope: Some(crate::span(n)), defs, stated: false, weak: false };
            for (i, p) in taken.into_iter().enumerate() { self.bind(p, src, Some(format!("{base}#{i}")), &to, 0); }
        }
    }
    /// `list.map@0` for the function in `list.map((x) => …)`.
    fn handed(&self, at: Path, n: Node, src: &str, seen: &Seen) -> Option<String> {
        let args = at.parent(n)?;
        let call = at.parent(args)?;
        let (_, f, a) = self.y.calls.iter().find(|c| c.0 == call.kind())?;
        if call.child_by_field_name(a) != Some(args) { return None; }
        let i = children(args).filter(|c| !c.kind().ends_with("comment")).position(|c| c == n)?;
        Some(format!("{}@{i}", self.read(call.child_by_field_name(f)?, src, seen, 0)?))
    }
    /// What the names of a pattern hold if it is given `of`.
    fn bind(&mut self, p: Node, src: &str, of: Option<String>, to: &To, depth: u8) {
        if depth > 8 { return; }
        let of = of.filter(|t| t.len() <= self.long);
        let k = p.kind();
        if let Some((_, how)) = self.y.patterns.iter().find(|x| x.0 == k).copied() {
            match how {
                Pat::Same(f) => if let Some(x) = part(p, f) { self.bind(x, src, of, to, depth + 1) },
                Pat::Row => for (i, x) in row(p) { self.bind(x, src, of.as_ref().map(|t| format!("{t}[{i}]")), to, depth + 1) },
                Pat::Parts(key, value) => for x in children(p) {
                    match (x.child_by_field_name(key), x.child_by_field_name(value)) {
                        (Some(a), Some(b)) => self.bind(b, src, of.as_ref().map(|t| format!("{t}.{}", text(a, src))), to, depth + 1),
                        _ => { let x = if x.named_child_count() > 0 { x.named_child(0).unwrap_or(x) } else { x }; self.bind(x, src, of.as_ref().map(|t| format!("{t}.{}", text(x, src))), to, depth + 1) }
                    }
                },
                Pat::Of(f) => {
                    let Some(t) = p.child_by_field_name(f) else { return };
                    let name = text(t, src);
                    let whole = self.y.hands_on.contains(&name);
                    // An error is no part of what went well.
                    let of = if whole { of } else if name == "Err" { None } else { self.typed(name).map(|t| format!(":{t}")) };
                    for (i, x) in children(p).filter(|x| *x != t).enumerate() {
                        let inner = |k: &str| of.as_ref().map(|t| if whole { format!("{t}?") } else { format!("{t}.{k}") });
                        match (x.child_by_field_name("name"), x.child_by_field_name("pattern")) {
                            (Some(a), Some(b)) => self.bind(b, src, inner(text(a, src)), to, depth + 1),
                            (Some(a), None) => self.bind(a, src, inner(text(a, src)), to, depth + 1),
                            _ => self.bind(x, src, inner(&i.to_string()), to, depth + 1),
                        }
                    }
                }
            }
            return;
        }
        if k.ends_with("parameter") && let Some(x) = p.child_by_field_name("pattern") { return self.bind(x, src, of, to, depth + 1); }
        // `self.x = …` is a part of the type around.
        if let Some((_, o, m)) = self.y.members.iter().find(|m| m.0 == k) {
            let (Some(o), Some(m)) = (p.child_by_field_name(o), p.child_by_field_name(m)) else { return };
            if !self.y.this.contains(&text(o, src)) { return; }
            let mut c = to.within;
            while let Some(d) = c { let x = &to.defs[d as usize]; if x.kind.is_type() || x.kind == SymbolKind::Impl { break; } c = x.parent; }
            if c.is_some() && of.is_some() { self.keep(c, text(m, src).into(), of, to.stated); }
            return;
        }
        let name = text(p, src);
        if !plain(name.trim_start_matches('#')) { return; }
        if let Some(scope) = to.scope.or_else(|| to.locals.iter().find(|l| l.name == name).map(|l| l.scope)).or_else(|| smallest(to.seen, name, to.at)) {
            let v = self.by.entry(name.into()).or_default();
            if !to.weak || v.iter().all(|t| t.scope != scope) { v.push(Typing { at: to.at, scope, of, loose: false }); }
            return;
        }
        match to.parent {
            None => {
                let loose = !to.defs.iter().rev().take_while(|d| d.name_span.end > to.at).any(|d| d.name_span.start == p.start_byte() as u32);
                self.by.entry(name.into()).or_default().push(Typing { at: to.at, scope: Span { start: 0, end: u32::MAX }, of: of.clone(), loose });
                if !loose { self.keep(None, name.into(), of, to.stated); }
            }
            Some(p) if to.defs[p as usize].kind != SymbolKind::Impl => self.keep(Some(p), name.into(), of, to.stated),
            _ => {}
        }
    }
    /// What is stated counts; else the first word on something, unless a
    /// later one disagrees.
    fn keep(&mut self, of: Option<u32>, name: String, holds: Option<String>, stated: bool) {
        let of = of.unwrap_or(NONE);
        let holds = holds.filter(|h| h.len() <= self.long);
        match self.at.get(&(of, name.clone())) {
            Some(i) => {
                let h = &mut self.out[*i];
                if stated && !h.stated { h.holds = holds.unwrap_or_default(); h.stated = true; }
                else if !h.stated && let Some(x) = holds && x != h.holds { h.holds.clear(); }
            }
            None => { self.at.insert((of, name.clone()), self.out.len()); self.out.push(Said { of, name, holds: holds.unwrap_or_default(), stated }); }
        }
    }
    fn read(&self, n: Node, src: &str, seen: &Seen, depth: u8) -> Option<String> {
        if depth > 24 { return None; }
        let (kind, next) = (n.kind(), |n: Node| self.read(n, src, seen, depth + 1));
        let y = &self.y;
        if y.this.contains(&text(n, src)) { return Some("this".into()); }
        if y.same.contains(&kind) { return next(part(n, "")?); }
        if y.first.contains(&kind) { return next(n.named_child(0)?).or_else(|| Some(format!(":{}", self.typed(text(part(n, "")?, src))?))); }
        if y.settles.contains(&kind) { return Some(format!("{}?", next(n.named_child(0)?)?)); }
        if let Some((_, t)) = y.makes.iter().find(|m| m.0 == kind) {
            // `x as const` says nothing new.
            if t.is_empty() && n.named_child_count() == 1 { return next(n.named_child(0)?); }
            let t = part(n, t)?;
            // `New[string](3)`: `New` may be a function just as well as a type.
            if y.dialect == Dialect::Go && kind == "type_conversion_expression" && t.kind() == "generic_type" {
                let (of, made) = (t.child_by_field_name("type")?, t.child_by_field_name("type_arguments")?);
                // `all[k](3)` calls an element of what is known here.
                if t.child_by_field_name("type").is_some_and(|t| t.kind() == "type_identifier") && let Some(v) = self.holds(text(of, src), of.start_byte() as u32, seen).filter(|v| v != text(of, src)) { return self.short(format!("{v}[*]()")); }
                let made = children(made).map(|c| self.typed(text(c, src)).unwrap_or("?".into())).collect::<Vec<_>>().join(",");
                return self.short(format!("{}<{made}>()", text(of, src)));
            }
            let made = n.child_by_field_name("type_arguments").map_or("", |a| text(a, src));
            return self.short(format!(":{}", self.typed(&format!("{}{made}", text(t, src)))?));
        }
        if y.objects.contains(&kind) {
            // `{ ...words, more }` has the parts of `words` too.
            let more = children(n).filter(|c| c.kind() == "spread_element").filter_map(|c| next(c.named_child(0)?)).filter_map(|e| match e.strip_prefix(':') {
                Some(t) => (!t.contains(['.', '(', '['])).then(|| t.to_string()),
                None => e.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '.')).then(|| format!("'{}", e.replace('.', "/"))),
            });
            let all: Vec<String> = std::iter::once(format!("{{{}}}", self.now?)).chain(more).collect();
            return self.short(format!(":{}", all.join("|")));
        }
        if y.lists.contains(&kind) { let one = children(n).find(|c| !c.kind().ends_with("comment"))?; let t = next(one)?; return self.short(format!(":List<{}>", t.strip_prefix(':').filter(|t| !t.ends_with(['?', ']', ')']))?)); }
        if let Some((_, c)) = y.choices.iter().find(|m| m.0 == kind) {
            if kind == "binary_expression" || kind == "boolean_operator" {
                let o = text(n.child_by_field_name("operator")?, src);
                return match o { "??" | "||" | "or" => next(n.child_by_field_name("left")?).or_else(|| next(n.child_by_field_name("right")?)), "&&" | "and" => next(n.child_by_field_name("right")?), _ => None };
            }
            return next(part(n, c)?).or_else(|| next(n.child_by_field_name("alternative")?));
        }
        if let Some((_, f, a)) = y.calls.iter().find(|m| m.0 == kind) { return self.call(n, n.child_by_field_name(f)?, n.child_by_field_name(a), src, seen, depth); }
        if let Some((_, o)) = y.elements.iter().find(|m| m.0 == kind) {
            let of = next(part(n, o)?)?;
            let key = n.child_by_field_name("index").map_or("", |i| text(i, src)).trim_matches(['"', '\'']);
            return self.short(if y.dialect == Dialect::TypeScript && plain(key) && !key.starts_with(|c: char| c.is_ascii_digit()) && text(n.child_by_field_name("index")?, src).starts_with(['"', '\'']) { format!("{of}.{key}") } else { format!("{of}[*]") });
        }
        if let Some((_, o, m)) = y.members.iter().find(|m| m.0 == kind) {
            let m = text(n.child_by_field_name(m)?, src);
            // `Store::<T>::new`, `<T as Store>::new`.
            let Some(o) = n.child_by_field_name(o) else { return Some(m.into()) };
            let sep = if kind.starts_with("scoped") { "::" } else { "." };
            let of = if o.kind() == "generic_type" { text(o, src).split("::<").next()?.split('<').next()?.to_string() } else { next(o)? };
            return self.short(format!("{of}{sep}{m}"));
        }
        if kind == "generic_function" { return next(n.child_by_field_name("function")?); }
        // `New[K, V]`, which cannot be an element of anything.
        if kind == "type_instantiation_expression" { return next(n.named_child(0)?); }
        if kind.ends_with("identifier") || kind == "crate" || kind == "super" { return self.holds(text(n, src), n.start_byte() as u32, seen); }
        None
    }
    fn short(&self, s: String) -> Option<String> { (s.len() <= self.long).then_some(s) }
    fn call(&self, n: Node, f: Node, args: Option<Node>, src: &str, seen: &Seen, depth: u8) -> Option<String> {
        let y = &self.y;
        let given: Vec<Node> = args.into_iter().flat_map(children).filter(|c| !c.kind().ends_with("comment")).collect();
        if y.hands_on.contains(&text(f, src)) { return self.read(*given.first()?, src, seen, depth + 1); }
        if y.given_types.contains(&text(f, src)) { return Some(format!(":{}", self.typed(text(*given.first()?, src))?)); }
        if let Some((_, m)) = y.turns.iter().find(|t| t.0 == text(f, src)) {
            let of = self.read(*given.first()?, src, seen, depth + 1)?;
            return self.short(if m.is_empty() { of } else if m.starts_with('[') { format!("{of}{m}") } else { format!("{of}.{m}()") });
        }
        let made = n.child_by_field_name("type_arguments").or_else(|| f.child_by_field_name("type_arguments")).map(|a| text(a, src));
        let made = made.and_then(|t| self.typed(&format!("T{}", t.trim_start_matches("::")))).map(|t| t[1..].to_string()).unwrap_or_default();
        let mut callee = self.read(f, src, seen, depth + 1)?;
        // `New[string](3)`: whoever knows whether `New` is a function can tell
        // whether that is a type.
        if y.dialect == Dialect::Go && f.kind() == "index_expression" && let Some(of) = callee.strip_suffix("[*]")
            && let Some(t) = f.child_by_field_name("index").filter(|i| i.kind() == "identifier" || i.kind().ends_with("_type")).and_then(|i| self.typed(text(i, src))) { callee = format!("{of}[{t}]"); }
        // `Store::default()`: it does not say so itself.
        if let Some((t, name)) = callee.rsplit_once("::") && y.gives.contains(&name) && !callee.contains(['(', '.']) { return Some(format!(":{}", t.replace("::", "/"))); }
        let back = given.iter().enumerate().find_map(|(i, a)| {
            if y.literals.contains(&a.kind()) { return self.gives_back(&format!("{callee}@{i}"), *a, src, seen, depth); }
            // `.map(Store::new)`.
            (a.kind() == "scoped_identifier").then(|| self.read(*a, src, seen, depth + 1)).flatten().map(|a| if a.rsplit("::").next().is_some_and(|l| l.starts_with(char::is_uppercase)) { a } else { format!("{a}()") })
        });
        self.short(format!("{callee}{made}({})", back.map(|b| format!("={b}")).unwrap_or_default()))
    }
    /// What a function gives back that is written where it is handed over.
    fn gives_back(&self, base: &str, f: Node, src: &str, seen: &Seen, depth: u8) -> Option<String> {
        if depth > 6 { return None; }
        let mut body = f.child_by_field_name("body")?;
        if body.kind().ends_with("block") {
            let last = part(body, "")?;
            body = if last.kind() == self.y.returns { last.named_child(0)? } else if self.y.dialect == Dialect::Rust && !last.kind().ends_with("_statement") && last.kind() != "let_declaration" { last } else { return None };
        }
        let before = self.ahead.borrow().len();
        for (i, p) in parameters(f).into_iter().enumerate() { self.name_ahead(p, src, format!("{base}#{i}"), 0); }
        let out = self.read(body, src, seen, depth + 1);
        self.ahead.borrow_mut().truncate(before);
        out
    }
    fn name_ahead(&self, p: Node, src: &str, of: String, depth: u8) {
        if depth > 4 { return; }
        match self.y.patterns.iter().find(|x| x.0 == p.kind()).map(|x| x.1) {
            Some(Pat::Same(f)) => if let Some(x) = part(p, f) { self.name_ahead(x, src, of, depth + 1) },
            Some(Pat::Row) => for (i, x) in row(p) { self.name_ahead(x, src, format!("{of}[{i}]"), depth + 1) },
            Some(Pat::Parts(k, v)) => for x in children(p) {
                match (x.child_by_field_name(k), x.child_by_field_name(v)) { (Some(a), Some(b)) => self.name_ahead(b, src, format!("{of}.{}", text(a, src)), depth + 1), _ => self.ahead.borrow_mut().push((text(x, src).into(), Some(format!("{of}.{}", text(x, src))))) }
            },
            Some(Pat::Of(_)) => {}
            None => {
                let (name, stated) = match p.child_by_field_name("pattern") { Some(x) => (text(x, src), p.child_by_field_name("type").and_then(|t| self.typed(text(t, src))).map(|t| format!(":{t}"))), None => (text(p, src), None) };
                if plain(name) { self.ahead.borrow_mut().push((name.into(), Some(stated.unwrap_or(of)))); }
                else if let Some(x) = p.child_by_field_name("pattern") { self.name_ahead(x, src, of, depth + 1); }
            }
        }
    }
    /// `require("a")`, or a part of it.
    fn module(&self, v: Node, src: &str) -> bool {
        if self.y.modules.is_empty() { return false; }
        let v = self.y.members.iter().find(|m| m.0 == v.kind()).and_then(|m| v.child_by_field_name(m.1)).unwrap_or(v);
        self.y.calls.iter().find(|c| c.0 == v.kind()).and_then(|c| v.child_by_field_name(c.1)).is_some_and(|f| self.y.modules.contains(&text(f, src)))
    }
    /// A name as an expression without local variables.
    fn holds(&self, name: &str, at: u32, seen: &Seen) -> Option<String> {
        if let Some((_, of)) = self.ahead.borrow().iter().rev().find(|x| x.0 == name) { return of.clone(); }
        match smallest(seen, name, at) {
            Some(l) => self.by.get(name)?.iter().rev().find(|t| t.at <= at && t.scope == l)?.of.clone(),
            None => match self.loose(name, at) { Some(t) => t.of.clone(), None => Some(name.into()) },
        }
    }
    pub fn loose(&self, name: &str, at: u32) -> Option<&Typing> { self.by.get(name)?.iter().rev().find(|t| t.at <= at && t.scope.end == u32::MAX).filter(|t| t.loose) }
    /// The same for what stands before a member: `cache.items` of
    /// `cache.items.get()`.
    pub fn before(&self, q: &str, at: u32, seen: &Seen) -> Option<String> {
        let n = q.find(['.', ':', '?', '!', '(', '[']).unwrap_or(q.len());
        // In Python `self` is a parameter like any other.
        let of = if self.y.this.contains(&&q[..n]) { "this".to_string() } else { self.holds(&q[..n], at, seen)? };
        let rest = &q[n..];
        rest.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '$' | '?' | '!' | '(' | ')' | '[' | ']' | '*')).then(|| format!("{of}{}", if self.y.dialect == Dialect::Rust { rest.to_string() } else { rest.replace(['?', '!'], "") }))
    }
    /// A local name for something that has one of its own.
    pub fn stands(&self, name: &str, at: u32, seen: &Seen) -> Option<String> {
        self.holds(name, at, seen).filter(|e| e != name && !e.starts_with("super") && e.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '.' | ':')) && !e.starts_with(':'))
    }
    /// The bound of a type that the code around is made for.
    pub fn generic(&self, name: &str) -> Option<String> {
        self.generics.iter().rev().find(|g| g.name == name)?.bound.as_ref().and_then(|b| self.of_type(b, false)).map(|b| format!(":{b}"))
    }
    /// The object that a member is asked of.
    pub fn object(&self, at: Path, n: Node, src: &str, seen: &Seen) -> Option<String> {
        let p = at.parent(n)?;
        let (_, o, _) = self.y.members.iter().find(|m| m.0 == p.kind())?;
        self.read(p.child_by_field_name(o)?, src, seen, 0)
    }
    /// Ordered, so that one can be looked up.
    pub fn done(self) -> Vec<HoldFact> {
        let mut v: Vec<HoldFact> = self.out.into_iter().filter(|h| !h.holds.is_empty()).map(|h| HoldFact { of: h.of, name: h.name, holds: h.holds }).collect();
        v.sort_by(|a, b| (a.of, &a.name).cmp(&(b.of, &b.name)));
        v
    }
}
/// Where the names of a pattern go.
struct To<'a> { at: u32, parent: Option<u32>, within: Option<u32>, locals: &'a [crate::Local], seen: &'a Seen, scope: Option<Span>, defs: &'a [DefFact], stated: bool,
    /// Says only that there are such names, nothing on what they hold.
    weak: bool }

fn parameters(f: Node) -> Vec<Node> {
    match f.child_by_field_name("parameters") {
        Some(p) => children(p).filter(|c| !matches!(c.kind(), "self_parameter" | "attribute_item") && !c.kind().ends_with("comment")).collect(),
        None => f.child_by_field_name("parameter").into_iter().collect(),
    }
}
fn smallest(seen: &Seen, name: &str, at: u32) -> Option<Span> { seen.get(name)?.iter().filter(|s| s.start <= at && at < s.end).min_by_key(|s| s.end - s.start).copied() }
