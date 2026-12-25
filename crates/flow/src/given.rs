//! What one call gives and what one function takes, as it is written: enough
//! to say which argument is for which parameter, without following any value.

use crate::Position;
use crate::words::Words;
use aperture_module_api::flow::{Form, Part};
use aperture_module_api::tree_sitter::{Node, Tree};
use aperture_module_api::{FactsView, Vocabulary};

/// A parameter: its name as it is written, and what it is if none is given.
#[derive(Clone, Debug, PartialEq)]
pub struct Takes { pub position: Position, pub name: String, pub default: Option<String> }
/// What a call gives. `at` is where the text of a value starts in the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Given { pub position: Position, pub text: String, pub at: u32 }

/// A file that such questions are asked of.
pub struct Written<'a> { files: &'a dyn FactsView, path: &'a str, src: &'a str, v: &'static Vocabulary, tree: Tree }
impl<'a> Written<'a> {
    pub fn new(files: &'a dyn FactsView, path: &'a str, src: &'a str) -> Option<Self> { Some(Written { files, path, src, v: files.vocabulary(path)?, tree: files.parse(path, src)? }) }
    /// What the function takes whose name starts here; `None` if there is no
    /// function with code, or a decorator says what it takes.
    pub fn takes(&self, name: u32) -> Option<Vec<Takes>> {
        let r = Reader::new(&self.tree, self.v, self.src);
        let mut n = r.at(name)?;
        while !matches!(r.w.form(n), Form::Function { .. }) {
            // `const f = (a) => …`, `f = lambda a: …`, `f = (a) => …` in a class.
            n = match r.w.form(n) {
                Form::Declare { value, .. } | Form::Assign { value, .. } | Form::Later { value, .. } => { let v = r.core(r.part(n, value)?); if matches!(r.w.form(v), Form::Function { .. }) { v } else { return None } }
                _ => n.parent()?,
            };
        }
        let Form::Function { name: own, receiver, lone, parameters, body, .. } = r.w.form(n) else { return None };
        // The name may be that of something smaller in here; and what has no
        // code here is written elsewhere, which settles what it takes.
        if r.part(n, own).is_some_and(|o| !o.byte_range().contains(&(name as usize))) { return None; }
        r.part(n, body)?;
        if n.parent().is_some_and(|p| r.w.flow.decorated.is_some_and(|d| d.0 == p.kind())) { return None; }
        let mut out = vec![];
        let (mut at, mut named) = (0, false);
        for k in r.part(n, receiver).map_or(vec![], |l| r.live(l)) { r.taken(k, true, &mut at, &mut named, &mut out); }
        for k in r.part(n, lone).into_iter().chain(r.part(n, parameters).map_or(vec![], |l| r.live(l))) { r.taken(k, false, &mut at, &mut named, &mut out); }
        Some(out)
    }
    /// What the call gives whose function is named here; `None` if it is no
    /// call. The object of a method comes first.
    pub fn gives(&self, name: u32) -> Option<Vec<Given>> {
        let r = Reader::new(&self.tree, self.v, self.src);
        let mut n = r.at(name)?;
        loop {
            match r.w.form(n) {
                Form::Call { callee, .. } if r.part(n, callee).is_some_and(|c| r.named(c, name as usize)) => return r.given(n),
                // The grammar sees only tokens here, which may still be code.
                Form::Macro { body, .. } => {
                    let b = r.part(n, body).filter(|b| b.byte_range().contains(&(name as usize)))?;
                    let (from, code) = (b.start_byte() + 1, self.src.get(b.start_byte() + 1..b.end_byte().checked_sub(1)?)?);
                    return self.files.opaque(self.path)?.1.iter().find_map(|(a, z)| {
                        let text = format!("{a}{code}{z}");
                        let tree = self.files.parse(self.path, &text).filter(|t| !t.root_node().has_error())?;
                        // As far as the file is behind this text.
                        let by = from as i64 - a.len() as i64;
                        let inner = Written { files: self.files, path: self.path, src: &text, v: self.v, tree };
                        let mut g = inner.gives((name as i64 - by) as u32)?;
                        for x in &mut g { x.at = (x.at as i64 + by) as u32; }
                        Some(g)
                    });
                }
                _ => n = n.parent()?,
            }
        }
    }
}
struct Reader<'t> { w: std::rc::Rc<Words>, src: &'t str, tree: &'t Tree }
impl<'t> Reader<'t> {
    fn new(tree: &'t Tree, v: &Vocabulary, src: &'t str) -> Self { Reader { w: Words::of(&tree.language(), v), src, tree } }
    fn at(&self, i: u32) -> Option<Node<'t>> { self.tree.root_node().descendant_for_byte_range(i as usize, i as usize + 1) }
    fn text(&self, n: Node) -> String { self.src[n.byte_range()].split_whitespace().collect::<Vec<_>>().join(" ") }
    fn live(&self, n: Node<'t>) -> Vec<Node<'t>> { self.w.live(n) }
    fn part(&self, n: Node<'t>, p: Part) -> Option<Node<'t>> { self.w.part(n, p) }
    fn core(&self, n: Node<'t>) -> Node<'t> { self.w.core(n) }
    /// Is what is called named here: `f`, the last of `a.f` or of `a::f`?
    fn named(&self, callee: Node<'t>, at: usize) -> bool {
        let c = self.core(callee);
        let n = match self.w.form(c) { Form::Member { name, .. } => self.part(c, name).unwrap_or(c), _ => c };
        n.byte_range().contains(&at) && !self.src[at..n.end_byte()].split(['<', '(']).next().unwrap_or("").contains([':', '.'])
    }
    fn given(&self, n: Node<'t>) -> Option<Vec<Given>> {
        let Form::Call { callee, arguments } = self.w.form(n) else { return None };
        let give = |position, k: Node| Given { position, text: self.text(k), at: k.start_byte() as u32 };
        let mut out = vec![];
        let c = self.core(self.part(n, callee)?);
        if let Form::Member { object, .. } = self.w.form(c) && let Some(o) = self.part(c, object) { out.push(give(Position::Receiver, o)); }
        let Some(a) = self.part(n, arguments) else { return Some(out) };
        let mut spread = false;
        let list = if self.w.form(a) == Form::Arguments { self.live(a) } else { vec![a] };
        for (i, k) in list.into_iter().enumerate() {
            out.push(match self.w.form(k) {
                Form::Spread => { spread = true; give(Position::Rest, k) }
                Form::Pair { key, value } => match (self.part(k, key), self.part(k, value)) { (Some(a), Some(v)) => give(Position::Named(self.text(a)), v), _ => give(Position::Rest, k) },
                _ if spread => give(Position::Rest, k),
                _ => give(Position::At(i as u32), k),
            });
        }
        Some(out)
    }
    fn taken(&self, k: Node<'t>, receiver: bool, at: &mut u32, named: &mut bool, out: &mut Vec<Takes>) {
        let (targets, value, receiver, many) = match self.w.form(k) {
            Form::Parameter { target, value, receiver: r, many } => (self.w.parts(k, target), self.part(k, value), receiver || r, many),
            Form::Default { target, value } => (self.w.parts(k, target), self.part(k, value), receiver, false),
            Form::Spread if self.live(k).is_empty() => { *named = true; return; }
            _ => (vec![k], None, receiver, false),
        };
        if targets.is_empty() { *at += 1; }
        for t in targets {
            let receiver = receiver || *at == 0 && out.is_empty() && self.w.flow.this.contains(&self.text(t).as_str());
            let rest = many || self.w.form(self.core(t)) == Form::Spread;
            let position = if receiver { Position::Receiver } else if self.w.flow.names_left.is_some_and(|k| self.core(t).kind() == k) { Position::NamesLeft } else if rest { Position::Rest } else if *named { Position::Named(self.text(t)) } else { Position::At(*at) };
            if !receiver { *at += 1; }
            *named |= rest;
            // One that is taken apart where it comes in has no name.
            let name = if self.w.form(self.core(t)) == Form::Name { self.text(self.core(t)) } else { String::new() };
            out.push(Takes { position, name, default: value.map(|v| self.text(v)) });
        }
    }
}

/// What a call gives for one parameter.
#[derive(Clone, Debug, PartialEq)]
pub enum For<'g> { Value(&'g Given), /// Nothing, so that it is its default.
    Nothing, /// It cannot be told, as after `...list`.
    Unknown }
/// Which argument is for which parameter, in the order of the parameters.
pub fn matched<'g>(takes: &[Takes], gives: &'g [Given], explicit: bool) -> Vec<For<'g>> {
    // `Cart::total(cart, 1)` gives the object as if it was the first one.
    let object = takes.iter().any(|t| t.position == Position::Receiver);
    let first = (object && explicit) as u32;
    let open = gives.iter().any(|g| g.position == Position::Rest);
    takes.iter().map(|t| {
        let of = |p: &Position| gives.iter().find(|g| g.position == *p);
        let by_name = || (!t.name.is_empty()).then(|| of(&Position::Named(t.name.clone()))).flatten();
        let found = match &t.position {
            Position::At(i) => of(&Position::At(i + first)).or_else(by_name),
            Position::Named(_) => by_name(),
            Position::Receiver if explicit => of(&Position::At(0)),
            Position::Receiver => of(&Position::Receiver),
            _ => return For::Unknown,
        };
        match found { Some(g) => For::Value(g), None if open => For::Unknown, None => For::Nothing }
    }).collect()
}
