//! What a name holds, as far as one file tells, written so that it means the
//! same in the whole file: local variables are replaced by what they hold.
//! Who has all files can find out which type that is.
//!
//! `:T`       something of the type `T`, as `written` spells types
//! `a.b`      a part; `a::b` the same through a path
//! `f()`      what a call gives back; `f(=x)` if it was handed a function
//!            that gives back `x`; `f<T>()` if it was made for `T`
//! `x[]`      an element, `x[*]` the one at an index or a key, `x[1]` the
//!            second of several in a row, `x[1*]` if it was asked for by `1`
//! `x?`       what is in it once it is waited for or did not fail
//! `f@0#1`    the second thing given to the function that `f` takes first
//! `f%0`      what `f` wants its first argument to be
//! `f(+x)`    a call that is given `x`; `f(+x=y)` with a function as well
//! `[x]`      a list of such; `[x,y]` several in a row
//! `x~`       a promise of `x`; `x^` what `with x as y` makes `y`
//! `x&.k~a;`  `x` where its part `k` is `"a"`; `\` where it is not;
//!            `x&.k;` where it has a part `k`, `x\:T;` where it is no `T`,
//!            `x&!f;` where `f(x)` holds

mod narrow;
mod written;
pub use written::Dialect;

use crate::{Path, children, text};
use aperture_model::*;
use aperture_module_api::tree_sitter::Node;
use rustc_hash::FxHashMap;
use std::cell::RefCell;
use std::collections::BTreeMap;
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
    /// Operators that run a method of what stands before them.
    pub operators: &'static [(&'static str, &'static str)],
    /// What is written out and of what type that is; "" if it says so at its
    /// end, as `1u32` does.
    pub values: &'static [(&'static str, &'static str)],
    /// Lists written out.
    pub lists: &'static [&'static str],
    /// Objects written out, and types of such objects.
    pub objects: &'static [&'static str],
    /// Several values in one, `(a, b)`.
    pub tuples: &'static [&'static str],
    /// What a generator hands out.
    pub yields: &'static [&'static str],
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
    /// The function that promises a module. One that is not bound to a name at
    /// once goes by `brought`, as an import too.
    pub promises: &'static str,
}
/// The name that a module has which is brought in at `at` without one.
pub fn brought(at: usize) -> String { format!("import${at}") }
/// `import$12~?` is that module itself, as is what `then` hands on.
fn arrived(e: String) -> String {
    if !e.starts_with("import$") { return e; }
    let Some((a, b)) = e.split_once('~') else { return e };
    match b.strip_prefix('?').or_else(|| b.strip_prefix(".then@0#0")) { Some(r) => format!("{a}{r}"), None => e }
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
    /// What conditions tell of variables, by name.
    narrow: FxHashMap<String, Vec<narrow::Known>>,
    /// Names of parts that stand in patterns and in objects of a known type,
    /// by where they are: what has the part, and the definition around.
    parts: BTreeMap<u32, (Span, String, u32)>,
}
/// The node that the walk is at. `def` is the definition that it made,
/// `within` the one around.
#[derive(Clone, Copy)]
struct Here<'a, 't> { at: Path<'a, 't>, n: Node<'t>, kind: &'t str, src: &'a str, def: Option<u32>, within: Option<u32>, defs: &'a [DefFact], seen: &'a Seen }
/// How an expression is read, and how deep in others it stands.
#[derive(Clone, Copy)]
struct Reading<'a> { src: &'a str, seen: &'a Seen, depth: u8 }
fn is_list(n: Node) -> bool { matches!(n.kind(), "expression_list" | "pattern_list") }
fn part<'t>(n: Node<'t>, field: &str) -> Option<Node<'t>> {
    match field { "" => n.named_child(n.named_child_count().checked_sub(1)? as u32), "0" => n.named_child(0), f => n.child_by_field_name(f) }
}
/// `let f = |x| …;`: the variable is the definition.
fn plain(t: &str) -> bool { !t.is_empty() && t.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$') }

impl Reader {
    pub fn new(y: Types, long: usize) -> Self {
        Reader { y, long, by: Default::default(), around: vec![], generics: vec![], out: vec![], at: Default::default(), now: None, ahead: Default::default(), narrow: Default::default(), parts: Default::default() }
    }
    pub fn typed(&self, t: &str) -> Option<String> { self.of_type(t, true) }
    fn of_type(&self, t: &str, bounds: bool) -> Option<String> {
        let any = |n: &str| self.generics.iter().rev().find(|g| g.name == n).map(|g| g.bound.as_ref().filter(|_| bounds).and_then(|b| self.of_type(b, false)));
        written(t, &Around { dialect: self.y.dialect, def: self.now, any: &any, untold: self.y.untold })
    }
    /// `def` is the definition that this node made, `within` the one around;
    /// `locals` are the names that it binds.
    pub fn visit(&mut self, at: Path, n: Node, src: &str, def: Option<u32>, within: Option<u32>, defs: &[DefFact], locals: &[crate::Local], seen: &Seen) {
        if !n.is_named() { return; }
        let (kind, start) = (n.kind(), n.start_byte() as u32);
        while self.around.last().is_some_and(|a| a.1 <= start) { self.around.pop(); }
        while self.generics.last().is_some_and(|g| g.end <= start) { self.generics.pop(); }
        self.now = def.or(within);
        let h = Here { at, n, kind, src, def, within, defs, seen };
        // Definitions read their own types at once, so they look ahead; for
        // anything else it is early enough when the walk gets there.
        self.for_whole_files(h);
        self.type_parameters(h);
        if self.y.functions.contains(&kind) { self.function(at, n, src, def, within, defs, seen); }
        if matches!(self.y.dialect, Dialect::TypeScript | Dialect::Python) { self.conditions(at, n, src, seen); }
        self.supertypes(h);
        self.parts_of_known(h);
        self.gives(h);
        self.other_names(h);
        let to = To { at: start, parent: match def { Some(d) => defs[d as usize].parent, None => within }, within, locals, seen, scope: None, defs, stated: false, weak: false };
        self.loops(h, &to);
        self.branches(h, &to);
        if self.y.objects.contains(&kind) { return; }
        // A part of an object by the name of what it holds.
        if kind == "shorthand_property_identifier" { if let Some(d) = def { let of = self.read(n, src, seen, 0); self.keep(defs[d as usize].parent, text(n, src).into(), of, false); } return; }
        self.holder(h, to);
    }
    /// What all files see: `declare global { function shout(): void }`, and
    /// the name of a Go package.
    fn for_whole_files(&mut self, Here { n, kind, src, .. }: Here) {
        if kind == "ambient_declaration" && let Some(b) = n.named_child(0).filter(|b| b.kind() == "statement_block" && n.child(1).is_some_and(|g| g.kind() == "global")) {
            for d in children(b).map(|d| if d.kind() == "export_statement" { d.child_by_field_name("declaration").unwrap_or(d) } else { d }) {
                let names = d.child_by_field_name("name").into_iter().chain(children(d).filter_map(|v| v.child_by_field_name("name").filter(|_| v.kind() == "variable_declarator")));
                for name in names.collect::<Vec<_>>() { self.keep(None, format!("{FOR_ALL}{}", text(name, src)), Some(text(name, src).into()), true); }
            }
        }
        if self.y.dialect == Dialect::Go && kind == "package_clause" && let Some(name) = n.named_child(0) { self.keep(None, PACKAGE.into(), Some(text(name, src).into()), true); }
    }
    /// Names that stand for any type from here on.
    fn type_parameters(&mut self, Here { at, n, kind, src, def, .. }: Here) {
        let end = n.end_byte() as u32;
        // `func (q *Queue[T]) Peek() T` names what its type is made for.
        if self.y.dialect == Dialect::Go && kind == "method_declaration" && let Some(r) = n.child_by_field_name("receiver") {
            for name in text(r, src).split_once('[').and_then(|x| x.1.split_once(']')).into_iter().flat_map(|x| x.0.split(',')).map(str::trim).filter(|x| plain(x)) { self.generics.push(Generic { name: name.into(), end, bound: None }); }
        }
        if self.y.generics.contains(&kind) { if let Some(p) = at.parent(n) { self.generic_names(n, src, p.end_byte() as u32); } }
        else if def.is_some() || self.y.functions.contains(&kind) || self.y.aliases.iter().any(|a| a.0 == kind) {
            for c in children(n).filter(|c| self.y.generics.contains(&c.kind())) { self.generic_names(c, src, end); }
        }
        // `T = TypeVar("T")`.
        if self.y.dialect == Dialect::Python && kind == "assignment" && let (Some(l), Some(r)) = (n.child_by_field_name("left"), n.child_by_field_name("right")) && r.kind() == "call" && r.child_by_field_name("function").is_some_and(|f| matches!(text(f, src), "TypeVar" | "typing.TypeVar")) && plain(text(l, src)) {
            let bound = r.child_by_field_name("arguments").and_then(|a| children(a).find(|a| a.child_by_field_name("name").is_some_and(|n| text(n, src) == "bound"))).and_then(|a| a.child_by_field_name("value")).map(|b| text(b, src).to_string());
            self.generics.insert(0, Generic { name: text(l, src).into(), end: u32::MAX, bound });
        }
    }
    fn supertypes(&mut self, Here { n, kind, src, defs, seen, .. }: Here) {
        let Some(d) = self.now else { return };
        match self.y.dialect {
            Dialect::TypeScript if kind == "extends_clause" || kind == "class_heritage" && n.named_child(0).is_some_and(|c| !c.kind().ends_with("_clause")) =>
                if let Some(of) = n.child_by_field_name("value").or_else(|| n.named_child(0)) { self.heritage(d, defs[d as usize].kind.is_callable(), of, src, seen); },
            Dialect::Python if kind == "class_definition" => if let Some(of) = n.child_by_field_name("superclasses").and_then(|l| l.named_child(0)) { self.heritage(d, false, of, src, seen); },
            _ => {}
        }
    }
    /// What an object or a component is written for has the parts that it names.
    fn parts_of_known(&mut self, Here { at, n, kind, src, within, seen, .. }: Here) {
        let (key, of) = match kind {
            "pair" if self.y.dialect == Dialect::TypeScript => (n.child_by_field_name("key").filter(|k| k.kind() != "computed_property_name"), at.parent(n).filter(|p| p.kind() == "object")),
            "jsx_attribute" => (n.named_child(0), at.parent(n)),
            _ => return,
        };
        let (Some(key), Some(of)) = (key, of) else { return };
        if let Some(of) = if kind == "pair" { self.wanted(at, of, src, seen, 0) } else { self.component(of, src, seen) } { self.part_of(key, src, of, within, true); }
    }
    /// What the function around gives back or hands out here.
    fn gives(&mut self, Here { at, n, kind, src, seen, .. }: Here) {
        let Some(d) = self.around.last().and_then(|a| a.0) else { return };
        // An async function that does not say so gives back a promise.
        let script = self.y.dialect == Dialect::TypeScript;
        let later = |f: Option<Node>, of: Option<String>| if script && f.is_some_and(|f| text(f, src).starts_with("async") || f.child(0).is_some_and(|c| c.kind() == "async")) { of.map(|o| format!("{o}~")) } else { of };
        if self.y.yields.contains(&kind) && let Some(v) = n.named_child(0) {
            // `yield* all()`, `yield from all()`.
            let all = n.child(1).is_some_and(|c| matches!(c.kind(), "*" | "from"));
            let of = self.read(v, src, seen, 0).map(|v| if all { format!("[{v}[]]") } else { format!("[{v}]") });
            self.keep(Some(d), String::new(), of, false);
        }
        if kind == self.y.returns && let Some(v) = n.named_child(0) { let of = later(crate::ancestor(at, n, self.y.functions), self.read(v, src, seen, 0)); self.keep(Some(d), String::new(), of, false); }
        // `(x) => x.name`: the body is what it gives back.
        if let Some(p) = at.parent(n).filter(|p| self.y.functions.contains(&p.kind())) && p.child_by_field_name("body") == Some(n) && !kind.ends_with("block") {
            let of = later(Some(p), self.read(n, src, seen, 0));
            self.keep(Some(d), String::new(), of, false);
        }
    }
    /// Types that only stand for others: `type A = B`, `struct Id(u64)`.
    fn other_names(&mut self, Here { n, kind, src, def, .. }: Here) {
        if let Some((_, value)) = self.y.aliases.iter().find(|a| a.0 == kind) && let (Some(d), Some(v)) = (def, n.child_by_field_name(value)) {
            let own = format!("{{{d}}}");
            let of = self.typed(text(v, src)).map(|t| pieces(&t, '|').into_iter().filter(|p| *p != own).collect::<Vec<_>>().join("|")).filter(|t| !t.is_empty());
            self.keep(def, String::new(), of.map(|t| format!(":{t}")), true);
        }
        if self.y.rows.contains(&kind) && let Some(d) = self.now {
            let types: Vec<Node> = children(n).filter(|c| !matches!(c.kind(), "visibility_modifier" | "attribute_item" | "line_comment" | "block_comment")).collect();
            for (i, c) in types.into_iter().enumerate() { let of = self.typed(text(c, src)).map(|t| format!(":{t}")); self.keep(Some(d), i.to_string(), of, true); }
        }
    }
    fn loops(&mut self, Here { at, n, kind, src, seen, .. }: Here, to: &To) {
        let Some((_, left, right)) = self.y.each.iter().find(|h| h.0 == kind).copied() else { return };
        let (Some(p), Some(v)) = (part(n, left), part(n, right)) else { return };
        let of = self.read(v, src, seen, 0).map(|v| format!("{v}[]"));
        // `[x.name for x in list]`: the name is used before it is made.
        let to = &To { at: if self.y.dialect == Dialect::Python && kind != "for_statement" { at.parent(n).map_or(to.at, |p| p.start_byte() as u32) } else { to.at }, ..*to };
        // `for i, x := range list`, `for (const k in list)`.
        if self.y.dialect == Dialect::Go {
            if let Some(x) = p.named_child(1) { self.bind(x, src, of.clone(), to, 0); }
            // The first is a key, or all there is of a channel.
            if let Some(x) = p.named_child(0) { self.bind(x, src, of.map(|o| format!("{}.keys()[]", o.trim_end_matches("[]"))), to, 0); }
        }
        else if self.y.dialect != Dialect::TypeScript || n.child_by_field_name("operator").is_some_and(|o| text(o, src) == "of") { self.bind(p, src, of, to, 0); }
    }
    /// The branches of a choice, in which more is known of a type.
    fn branches(&mut self, Here { at, n, kind, src, seen, .. }: Here, to: &To) {
        if let Some((_, outer, name, ty)) = self.y.cases.iter().find(|h| h.0 == kind).copied() && let Some(name) = at.parent(n).filter(|p| p.kind() == outer).and_then(|p| p.child_by_field_name(name)) {
            let mut c = n.walk();
            let types: Vec<Node> = n.children_by_field_name(ty, &mut c).filter(|t| t.is_named()).collect();
            let of = if let [t] = types[..] { self.typed(text(t, src)).map(|t| format!(":{t}")) } else { None };
            for x in if name.kind().ends_with("_list") { children(name).collect() } else { vec![name] } { self.bind(x, src, of.clone(), to, 0); }
        }
        if let Some((_, pattern, outer, value)) = self.y.arms.iter().find(|h| h.0 == kind).copied() && let Some(p) = part(n, pattern) {
            let v = crate::ancestor(at, n, &[outer]).and_then(|o| part(o, value));
            let of = v.and_then(|v| self.read(v, src, seen, 0));
            self.bind(p, src, of, to, 0);
        }
    }
    /// A variable, parameter or field, by its type or its value.
    fn holder(&mut self, h: Here, to: To) {
        let Here { n, kind, src, def, seen, .. } = h;
        let Some((_, name, ty, value)) = self.y.holds.iter().find(|h| h.0 == kind).copied() else { return };
        // `struct { base; *kv.Store }`: a field by the name of its type.
        if self.y.dialect == Dialect::Go && kind == "field_declaration" && n.child_by_field_name("name").is_none() && let Some(t) = n.child_by_field_name("type").and_then(|t| self.typed(text(t, src))) {
            return self.keep(to.parent, t.split('<').next().unwrap_or("").rsplit('/').next().unwrap_or("").into(), Some(format!(":{t}")), true);
        }
        let Some(target) = part(n, if name.is_empty() { "0" } else { name }).or_else(|| part(n, "").filter(|x| kind == "as_pattern" && x.kind() == "identifier")) else { return };
        // The name of a part is no variable, though one may be called the same.
        let part_of = matches!(kind, "pair" | "public_field_definition" | "field_definition" | "property_signature" | "field_declaration");
        if part_of && def.is_none() { return; }
        let stated = n.child_by_field_name(ty).and_then(|t| self.typed(text(t, src)).or_else(|| self.tag(text(t, src)).filter(|_| part_of))).map(|t| format!(":{t}"));
        let to = To { stated: stated.is_some(), ..to };
        self.parameter_field(h, target, stated.as_ref());
        // `a, b int`: the names stand beside one another.
        if self.y.dialect == Dialect::Go && !name.is_empty() && matches!(kind, "parameter_declaration" | "field_declaration" | "var_spec") {
            let mut c = n.walk();
            let names: Vec<Node> = n.children_by_field_name(name, &mut c).collect();
            if names.len() > 1 { for t in names { self.bind(t, src, stated.clone(), &to, 0); } return; }
        }
        let v = if value.is_empty() { None } else { part(n, value).filter(|v| *v != target) };
        if part_of && self.y.dialect != Dialect::Go {
            let of = stated.or_else(|| v.and_then(|v| self.read(v, src, seen, 0)));
            return self.keep(to.parent, text(target, src).trim_matches(['"', '\'']).into(), of, to.stated);
        }
        if is_list(target) && let Some(v) = v { return self.several(target, v, src, &to); }
        if stated.is_none() && v.is_some_and(|v| self.module(v, src)) { return; }
        let to = To { weak: stated.is_none() && v.is_none(), ..to };
        let of = if kind == "as_pattern" { self.as_pattern(h, v) } else { stated.or_else(|| v.filter(|v| def.is_none() || !self.y.literals.contains(&v.kind())).and_then(|v| self.read(v, src, seen, 0))) };
        self.bind(target, src, of, &to, 0);
    }
    /// `kind: "circle"` tells one type of a union from the others.
    fn tag(&self, t: &str) -> Option<String> {
        let t = t.trim_start_matches([':', ' ']);
        (self.y.dialect == Dialect::TypeScript && t.len() <= 80 && t.starts_with(['"', '\''])).then(|| crate::squash(t).replace('\'', "\"").replace(' ', ""))
    }
    /// `constructor(private x: T)` makes a field too.
    fn parameter_field(&mut self, Here { n, kind, src, within, defs, .. }: Here, target: Node, stated: Option<&String>) {
        if !kind.ends_with("_parameter") || !(0..n.child_count()).filter_map(|i| n.child(i)).any(|c| self.y.fields.contains(&c.kind())) { return; }
        let mut c = within;
        while let Some(d) = c.filter(|d| !defs[*d as usize].kind.is_type()) { c = defs[d as usize].parent; }
        if c.is_some() { self.keep(c, text(target, src).into(), stated.cloned(), true); }
    }
    /// `a, b = b, a`, and `x, err := load()`.
    fn several(&mut self, targets: Node, v: Node, src: &str, to: &To) {
        let all: Vec<Node> = children(targets).collect();
        let single = if v.kind() == "expression_list" && v.named_child_count() == 1 { v.named_child(0) } else { (!is_list(v)).then_some(v) };
        let whole = single.and_then(|s| self.read(s, src, to.seen, 0));
        for (i, t) in all.iter().enumerate() {
            let of = match single {
                // `x, ok := m[k]` is one thing and a word on it.
                Some(s) if self.y.dialect == Dialect::Go && !self.y.calls.iter().any(|c| c.0 == s.kind()) => whole.clone().filter(|_| i == 0),
                Some(_) if all.len() == 1 => whole.clone(),
                Some(_) => whole.as_ref().map(|w| format!("{w}[{i}]")),
                None => v.named_child(i as u32).and_then(|v| self.read(v, src, to.seen, 0)),
            };
            self.bind(*t, src, of, to, 0);
        }
    }
    /// `with open(p) as f`, `case Cup() as c`.
    fn as_pattern(&self, Here { at, n, src, seen, .. }: Here, value: Option<Node>) -> Option<String> {
        let read = || self.read(value?, src, seen, 0);
        match at.parent(n).map_or("", |p| p.kind()) { "with_item" => read().map(|v| format!("{v}^")), "case_pattern" => self.class_pattern(n, src), _ => read() }
    }
    /// `key` names a part of what `of` is.
    fn part_of(&mut self, key: Node, src: &str, of: String, within: Option<u32>, sure: bool) {
        if of.len() > self.long || !plain(text(key, src)) { return; }
        let v = (crate::span(key), of, within.unwrap_or(NONE));
        if sure { self.parts.insert(v.0.start, v); } else { self.parts.entry(v.0.start).or_insert(v); }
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
            if self.y.dialect == Dialect::TypeScript && let Some((_, t)) = text(t, src).split_once(" is ") && let Some(t) = self.typed(t) { self.keep(own, "is".into(), Some(format!(":{t}")), true); }
            // A bound says what may be done with it, not which one comes back.
            let of = self.of_type(text(t, src), true).map(|t| format!(":{t}"));
            self.keep(Some(d), String::new(), of, true);
        }
        let mut taken = parameters(n);
        if self.y.dialect == Dialect::Python && taken.first().is_some_and(|p| self.y.this.contains(&text(*p, src))) { taken.remove(0); }
        if let Some(d) = own {
            for (i, p) in taken.iter().enumerate() {
                let Some(t) = p.child_by_field_name("type").and_then(|t| self.typed(text(t, src))) else { continue };
                if t.contains("fn(") || t.starts_with(char::is_uppercase) || t.starts_with(['$', '{']) || t.contains('$') { self.keep(Some(d), format!("@{i}"), Some(format!(":{t}")), true); }
            }
        }
        // What a function gets that is handed to another one.
        if self.y.literals.contains(&n.kind()) && let Some(base) = self.handed(at, n, src, seen) {
            let to = To { at: n.start_byte() as u32, parent: None, within, locals: &[], seen, scope: Some(crate::span(n)), defs, stated: false, weak: false };
            for (i, p) in taken.into_iter().enumerate() { self.bind(p, src, Some(arrived(format!("{base}#{i}"))), &to, 0); }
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
    /// See [`HERITAGE`]; `made` if the function `d` makes the class.
    fn heritage(&mut self, d: u32, made: bool, of: Node, src: &str, seen: &Seen) {
        let called = |x: Node| matches!(x.kind(), "call_expression" | "call");
        // `class Tagged extends Base`, where `Base` is what the function gets.
        if of.kind() == "identifier" && smallest(seen, text(of, src), of.start_byte() as u32).is_some() { return self.keep(Some(d), format!("{HERITAGE}0"), Some("@".into()), true); }
        if made {
            let v = self.read(of, src, seen, 0).map(|v| if called(of) { v } else { format!("{v}()") });
            return self.keep(Some(d), format!("{HERITAGE}0"), v, true);
        }
        let (mut c, mut i) = (Some(of), 0);
        while let Some(x) = c.filter(|x| i < 9 && (i > 0 || called(*x))) {
            let call = called(x);
            let v = self.read(x, src, seen, 0).map(|v| if call { v } else { format!("{v}()") });
            self.keep(Some(d), format!("{HERITAGE}{i}"), v, true);
            c = if call { x.child_by_field_name("arguments").and_then(|a| a.named_child(0)) } else { None };
            i += 1;
        }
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
                        (Some(a), Some(b)) => {
                            if let Some(t) = &of { self.part_of(a, src, t.clone(), to.within, to.stated); }
                            self.bind(b, src, of.as_ref().map(|t| format!("{t}.{}", text(a, src))), to, depth + 1);
                        }
                        _ => { let part = x.kind() != "rest_pattern"; let x = if x.named_child_count() > 0 { x.named_child(0).unwrap_or(x) } else { x }; if let Some(t) = of.as_ref().filter(|_| part) { self.part_of(x, src, t.clone(), to.within, to.stated); } self.bind(x, src, of.as_ref().map(|t| format!("{t}.{}", text(x, src))), to, depth + 1) }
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
            // `Cup.open = open_it`, `Cup.prototype.open = openIt`.
            let whose = text(o, src).trim_end_matches(".prototype");
            if to.within.is_none() && !self.y.this.contains(&whose) && whose.split('.').all(plain) && let Some(of) = of.as_ref().filter(|h| h.split('.').all(plain)) { return self.keep(None, format!("{whose}.{}", text(m, src)), Some(of.clone()), to.stated); }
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
    pub(crate) fn keep(&mut self, of: Option<u32>, name: String, holds: Option<String>, stated: bool) {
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
        let (kind, y, on) = (n.kind(), &self.y, Reading { src, seen, depth });
        let next = |n: Node| self.next(n, on);
        // `return class extends Base {}`: its parts are written in this function.
        if kind == "class" && y.dialect == Dialect::TypeScript { return self.around.last().and_then(|a| a.0).map(|d| format!(":{{{d}}}")); }
        if y.this.contains(&text(n, src)) { return Some("this".into()); }
        if y.dialect == Dialect::Go && kind == "unary_expression" && n.child(0).is_some_and(|o| o.kind() == "<-") { return Some(format!("{}[]", next(part(n, "")?)?)); }
        if y.same.contains(&kind) { return next(part(n, "")?); }
        if y.first.contains(&kind) { return next(n.named_child(0)?).or_else(|| Some(format!(":{}", self.typed(text(part(n, "")?, src))?))); }
        if y.settles.contains(&kind) { return Some(arrived(format!("{}?", next(n.named_child(0)?)?))); }
        if let Some((_, t)) = y.makes.iter().find(|m| m.0 == kind) { return self.made(n, t, on); }
        if let Some((_, t)) = y.values.iter().find(|v| v.0 == kind) {
            let own = text(n, src);
            let t = if t.is_empty() { &own[own.find(|c: char| c.is_alphabetic()).filter(|_| !own.starts_with("0x"))?..] } else { t };
            return Some(format!(":{t}"));
        }
        // A function without a definition that says what it gives back.
        if y.literals.contains(&kind) {
            if let Some(t) = n.child_by_field_name(y.result) { return self.short(format!("(=:{})", self.typed(text(t, src))?)); }
            return self.gives_back("?", n, src, seen, depth).and_then(|x| self.short(format!("(={x})")));
        }
        if y.objects.contains(&kind) { return self.written_out(n, on); }
        let mut parts = children(n).filter(|c| !c.kind().ends_with("comment"));
        if y.tuples.contains(&kind) { let all: Vec<String> = parts.map(|c| next(c).unwrap_or("?".into())).collect(); return if all.iter().all(|x| x == "?") { None } else { self.short(format!("[{},]", all.join(","))) }; }
        if y.lists.contains(&kind) { return self.short(format!("[{}]", next(parts.next()?)?)); }
        if let Some((_, c)) = y.choices.iter().find(|m| m.0 == kind) { return self.choice(n, c, on); }
        if let Some((_, f, a)) = y.calls.iter().find(|m| m.0 == kind) { return self.call(n, n.child_by_field_name(f)?, n.child_by_field_name(a), src, seen, depth); }
        if let Some((_, o)) = y.elements.iter().find(|m| m.0 == kind) { return self.element(n, part(n, o)?, on); }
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
    fn next(&self, n: Node, on: Reading) -> Option<String> { self.read(n, on.src, on.seen, on.depth + 1) }
    /// `new Cup()`, `Cup { size: 1 }`, `x as Cup`: `field` has the type.
    fn made(&self, n: Node, field: &str, on: Reading) -> Option<String> {
        let (kind, y, src) = (n.kind(), &self.y, on.src);
        // `x as const` says nothing new.
        if field.is_empty() && n.named_child_count() == 1 { return self.next(n.named_child(0)?, on); }
        let t = part(n, field)?;
        // `var row = struct{ id int }{id: 1}`.
        if t.kind() == "struct_type" { return Some(format!(":{{{}}}", self.now?)); }
        if y.dialect == Dialect::Go && kind == "type_conversion_expression" && t.kind() == "generic_type" { return self.converted(t, on); }
        let made = n.child_by_field_name("type_arguments").map_or("", |a| text(a, src));
        // `<Box>x`.
        let of = if t.kind() == "type_arguments" { text(t, src).trim_matches(['<', '>']) } else { text(t, src) };
        // `new m.Cup()` where `m` holds a module.
        let of = match of.split_once('.') { Some((m, r)) if !y.promises.is_empty() => match self.holds(m, n.start_byte() as u32, on.seen) { Some(h) if h.starts_with("import$") && plain(&h) => format!("{h}.{r}"), _ => of.into() }, _ => of.to_string() };
        let of = self.typed(&format!("{of}{made}"))?;
        // What it is given may say what it is made for.
        if kind == "new_expression" && made.is_empty() && !of.contains(['<', '$', '{', '\'', '|', '(']) && let Some(x) = self.first(n.child_by_field_name("arguments"), src, on.seen, on.depth) { return self.short(format!("{}(+{x})", of.replace('/', "."))).or_else(|| self.short(format!(":{of}"))); }
        self.short(format!(":{of}"))
    }
    /// `New[string](3)`: `New` may be a function just as well as a type.
    fn converted(&self, t: Node, on: Reading) -> Option<String> {
        let (of, made) = (t.child_by_field_name("type")?, t.child_by_field_name("type_arguments")?);
        let name = text(of, on.src);
        // `all[k](3)` calls an element of what is known here.
        if of.kind() == "type_identifier" && let Some(v) = self.holds(name, of.start_byte() as u32, on.seen).filter(|v| v != name) { return self.short(format!("{v}[*]()")); }
        let made = children(made).map(|c| self.typed(text(c, on.src)).unwrap_or("?".into())).collect::<Vec<_>>().join(",");
        self.short(format!("{name}<{made}>()"))
    }
    fn written_out(&self, n: Node, on: Reading) -> Option<String> {
        // `{ ...words, more }` has the parts of `words` too.
        let more = children(n).filter(|c| c.kind() == "spread_element").filter_map(|c| self.next(c.named_child(0)?, on)).filter_map(|e| match e.strip_prefix(':') {
            Some(t) => (!t.contains(['.', '(', '['])).then(|| t.to_string()),
            None => e.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '.')).then(|| format!("'{}", e.replace('.', "/"))),
        });
        let all: Vec<String> = std::iter::once(format!("{{{}}}", self.now?)).chain(more).collect();
        self.short(format!(":{}", all.join("|")))
    }
    /// One of several; the first that says something.
    fn choice(&self, n: Node, counts: &str, on: Reading) -> Option<String> {
        let side = |f: &str| self.next(n.child_by_field_name(f)?, on);
        if matches!(n.kind(), "binary_expression" | "boolean_operator" | "binary_operator") {
            let o = text(n.child_by_field_name("operator")?, on.src);
            if let Some((_, m)) = self.y.operators.iter().find(|x| x.0 == o) { return self.short(format!("{}.{m}()", side("left")?)); }
            return match o { "??" | "||" | "or" => side("left").or_else(|| side("right")), "&&" | "and" => side("right"), _ => None };
        }
        if counts == "*" { return children(n).find_map(|c| self.next(c, on)); }
        self.next(part(n, counts)?, on).or_else(|| side("alternative"))
    }
    /// `x[i]`: which element, where that can matter.
    fn element(&self, n: Node, of: Node, on: Reading) -> Option<String> {
        let of = self.next(of, on)?;
        let index = n.child_by_field_name("index");
        let key = index.or_else(|| n.child_by_field_name("subscript")).map_or("", |i| text(i, on.src)).trim_matches(['"', '\'']);
        let digit = |c: char| c.is_ascii_digit();
        self.short(match self.y.dialect {
            Dialect::TypeScript if plain(key) && !key.starts_with(digit) && text(index?, on.src).starts_with(['"', '\'']) => format!("{of}.{key}"),
            Dialect::Go => format!("{of}[*]"),
            _ if key.len() < 4 && !key.is_empty() && key.chars().all(digit) => format!("{of}[{key}*]"),
            _ => format!("{of}[*]"),
        })
    }
    fn short(&self, s: String) -> Option<String> { (s.len() <= self.long).then_some(s) }
    fn call(&self, n: Node, f: Node, args: Option<Node>, src: &str, seen: &Seen, depth: u8) -> Option<String> {
        let y = &self.y;
        let given: Vec<Node> = args.into_iter().flat_map(children).filter(|c| !c.kind().ends_with("comment")).collect();
        if !y.promises.is_empty() && text(f, src) == y.promises {
            let mut p = n.parent()?;
            while y.settles.contains(&p.kind()) || y.same.contains(&p.kind()) || y.first.contains(&p.kind()) { p = p.parent()?; }
            let named = y.holds.iter().any(|h| h.0 == p.kind()) && n.parent() != Some(p);
            return (!named).then(|| format!("{}~", brought(n.start_byte())));
        }
        if y.hands_on.contains(&text(f, src)) { return self.read(*given.first()?, src, seen, depth + 1); }
        if y.given_types.contains(&text(f, src)) { return Some(format!(":{}", self.typed(text(*given.first()?, src))?)); }
        if let Some((_, m)) = y.turns.iter().find(|t| t.0 == text(f, src)) {
            // `Promise.all([a(), b()])`: each of them, not a list of one kind.
            if *m == "all" && let Some(l) = given.first().filter(|l| self.y.lists.contains(&l.kind())) {
                let all: Vec<String> = children(*l).filter(|c| !c.kind().ends_with("comment")).map(|c| self.read(c, src, seen, depth + 1).map_or("?".into(), |c| format!("{c}?"))).collect();
                return self.short(format!("[{},]~", all.join(",")));
            }
            let of = self.read(*given.first()?, src, seen, depth + 1)?;
            return self.short(if m.is_empty() { of } else if m.starts_with('[') { format!("{of}{m}") } else { format!("{of}.{m}()") });
        }
        // `import_module("kit.a")` is `kit.a`.
        if y.dialect == Dialect::Python && matches!(text(f, src), "importlib.import_module" | "import_module") { return given.first().filter(|s| s.kind() == "string").map(|s| text(*s, src).trim_matches(['"', '\'']).to_string()).filter(|s| s.split('.').all(plain)); }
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
        if callee == "super" { return Some("super()".into()); }
        let back = back.map(|b| format!("={b}")).unwrap_or_default();
        // What it is made for may show in what it is given.
        let first = if made.is_empty() && !callee.contains(['(', '[']) { self.first(args, src, seen, depth).map(|x| format!("+{x}")) } else { None };
        first.and_then(|x| self.short(format!("{callee}({x}{back})"))).or_else(|| self.short(format!("{callee}{made}({back})")))
    }
    /// The first argument, if it is of a type at once: longer ones cost more
    /// than they tell.
    fn first(&self, args: Option<Node>, src: &str, seen: &Seen, depth: u8) -> Option<String> {
        let a = children(args?).find(|c| !c.kind().ends_with("comment"))?;
        if self.y.literals.contains(&a.kind()) || a.kind() == "keyword_argument" { return None; }
        self.read(a, src, seen, depth + 1).filter(|x| x.len() <= 40)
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
        for (i, p) in parameters(f).into_iter().enumerate() { self.name_ahead(p, src, arrived(format!("{base}#{i}")), 0); }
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
        if !self.narrow.is_empty() && let Some(of) = self.known(name, at, seen) { return Some(of.to_string()); }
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
    /// See `Reader::parts`.
    pub fn take_parts(&mut self) -> Vec<(Span, String, u32)> { std::mem::take(&mut self.parts).into_values().collect() }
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
