//! What becomes of each call: is it waited for, does anything take its
//! result, does something here catch its error, does it run on every way out?
//!
//! Read off the tree with the same words as the graphs. The answers are about
//! the text of one function; what a function goes through that is handed to
//! others is for them to say.

use crate::words::Words;
use aperture_model::Span;
use aperture_module_api::Vocabulary;
use aperture_module_api::flow::{Form, Part};
use aperture_module_api::tree_sitter::{Node, Tree};
use rustc_hash::FxHashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sure { Yes, No, /// The code around it may see to it, as a `with` may.
    Unseen, /// Not in the function it is in, which is handed to others.
    Elsewhere }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken { Nobody, /// It is thrown away on purpose, as by `void`.
    Dropped, Someone }
#[derive(Clone, Copy, Debug)]
pub struct Fate {
    pub call: Span,
    pub callee: Span,
    /// The last name of what is called.
    pub name: Span,
    pub arguments: Option<Span>,
    pub awaited: bool,
    pub taken: Taken,
    /// A test asks whether there is a result, as `if (!f())` does.
    pub asked: bool,
    /// `return f()`
    pub returned: bool,
    /// Is its error caught here, and does it end there?
    pub caught: Sure,
    /// Does it run however the function around it goes on?
    pub always: Sure,
    /// If the function it is in is handed to others, who gets it: what is
    /// called, or the name it is given under.
    pub handed: Option<Span>,
}
/// A test after which the code goes no further here: `if (x) return`.
#[derive(Clone, Copy, Debug)]
pub struct Guard { pub test: Span, /// The code that runs only if it did not.
    pub before: Span }
#[derive(Default)]
pub struct Fates { /// By where they start.
    pub calls: Vec<Fate>, pub guards: Vec<Guard> }

pub fn fates(src: &str, tree: &Tree, v: &Vocabulary) -> Fates {
    let w = Words::of(&tree.language(), v);
    let mut walk = Walk { w: &w, src, above: vec![], names: FxHashMap::default(), calls: vec![], guards: vec![] };
    let mut c = tree.walk();
    // Names first, as a use can come before.
    loop {
        let n = c.node();
        if matches!(walk.w.form(n), Form::Name | Form::Shorthand) { walk.names.entry(&src[n.byte_range()]).or_default().push(n.start_byte()); }
        if c.goto_first_child() { continue; }
        while !c.goto_next_sibling() { if !c.goto_parent() { break; } }
        if c.node().id() == tree.root_node().id() { break; }
    }
    let mut c = tree.walk();
    'all: loop {
        walk.visit(c.node());
        let here = c.node();
        if c.goto_first_child() { walk.above.push(here); continue; }
        while !c.goto_next_sibling() { if !c.goto_parent() { break 'all; } walk.above.pop(); }
    }
    walk.calls.sort_by_key(|f| (f.call.start, std::cmp::Reverse(f.call.end)));
    Fates { calls: walk.calls, guards: walk.guards }
}

struct Walk<'a, 't> { w: &'a Words, src: &'a str, above: Vec<Node<'t>>, names: FxHashMap<&'a str, Vec<usize>>, calls: Vec<Fate>, guards: Vec<Guard> }
fn span(n: Node) -> Span { Span { start: n.start_byte() as u32, end: n.end_byte() as u32 } }
impl<'a, 't> Walk<'a, 't> {
    fn text(&self, n: Node) -> &'a str { &self.src[n.byte_range()] }
    fn live(&self, n: Node<'t>) -> Vec<Node<'t>> { self.w.live(n) }
    fn part(&self, n: Node<'t>, p: Part) -> Option<Node<'t>> { self.w.part(n, p) }
    fn is(&self, n: Node<'t>, p: Part, child: Node<'t>) -> bool { self.part(n, p).is_some_and(|x| x.id() == child.id()) }
    fn core(&self, n: Node<'t>) -> Node<'t> { self.w.core(n) }
    /// Does the code never go on after this?
    fn leaves(&self, n: Node<'t>) -> bool {
        match self.w.form(n) {
            Form::Return | Form::Throw | Form::Break | Form::Continue => true,
            Form::Block | Form::Group | Form::Pass | Form::Catch { .. } => self.live(n).last().is_some_and(|k| self.leaves(*k)),
            _ => false,
        }
    }
    /// Does an error end here, on some way at least?
    fn absorbs(&self, catch: Node<'t>) -> bool {
        let mut k = catch;
        while let Some(last) = self.live(k).last().copied() {
            match self.w.form(last) { Form::Throw => return false, Form::Block | Form::Group | Form::Pass => k = last, _ => return true }
        }
        true
    }
    fn visit(&mut self, n: Node<'t>) {
        match self.w.form(n) {
            Form::Call { callee, arguments } => { if let Some(c) = self.part(n, callee) { let f = self.fate(n, c, self.part(n, arguments)); self.calls.push(f); } }
            Form::If { test, then, otherwise, .. } if self.part(n, otherwise).is_none() => {
                if let (Some(t), Some(b), Some(up)) = (self.part(n, test), self.part(n, then), self.above.last()) && self.leaves(b) {
                    self.guards.push(Guard { test: span(self.core(t)), before: Span { start: n.end_byte() as u32, end: up.end_byte() as u32 } });
                }
            }
            _ => {}
        }
    }
    fn fate(&self, n: Node<'t>, callee: Node<'t>, arguments: Option<Node<'t>>) -> Fate {
        let c = self.core(callee);
        let name = match self.w.form(c) { Form::Member { name, .. } => self.part(c, name).unwrap_or(c), _ => c };
        let (mut awaited, mut taken, mut caught, mut always) = (false, None, None, None);
        // Still the value itself, and still a promise.
        let (mut value, mut promise, mut with) = (true, true, false);
        let mut child = n;
        let mut handed = None;
        let (mut bare, mut asked, mut returned) = (true, false, false);
        let up: Vec<Node<'t>> = self.above.iter().rev().copied().collect();
        for (i, p) in up.iter().copied().enumerate() {
            let form = self.w.form(p);
            if bare {
                match form {
                    Form::Pass | Form::Await | Form::Group => {}
                    Form::Operate if self.text(p).starts_with('!') || self.text(p).starts_with("not ") => {}
                    Form::If { test, .. } | Form::ElseIf { test, .. } | Form::Loop { test, .. } => (asked, bare) = (self.is(p, test, child), false),
                    Form::Return => (returned, bare) = (child.id() == n.id(), false),
                    _ => bare = false,
                }
            }
            if value {
                match form {
                    Form::Pass => {}
                    Form::Await => (awaited, promise) = (true, false),
                    Form::If { test, then, otherwise, .. } if !self.is(p, test, child) && (self.is(p, then, child) || self.is(p, otherwise, child)) => {}
                    Form::Binary { right, .. } if self.is(p, right, child) => {}
                    Form::Operate if self.text(p).starts_with("void") => { value = false; taken = Some(Taken::Dropped); }
                    Form::Declare { target, value: v, .. } | Form::Assign { target, value: v } if self.is(p, v, child) => {
                        value = false;
                        let to = self.part(p, target).map(|t| self.core(t));
                        // A variable that nobody reads takes nothing.
                        let read = |t: Node<'t>| { let own = up[i..].iter().filter(|x| matches!(self.w.form(**x), Form::Function { .. })).last().map_or(0..self.src.len(), |f| f.byte_range()); self.names.get(self.text(t)).is_some_and(|v| v.iter().any(|s| *s != t.start_byte() && own.contains(s))) };
                        taken = Some(if to.is_some_and(|t| self.w.form(t) == Form::Name && !read(t)) { Taken::Nobody } else { Taken::Someone });
                    }
                    Form::Block | Form::Group | Form::Case { .. } | Form::Otherwise | Form::Finally | Form::Catch { .. } | Form::Try { .. } | Form::Loop { .. } | Form::Each { .. } | Form::Label { .. } | Form::Defer | Form::ElseIf { .. } | Form::If { .. } => {
                        value = false;
                        let last = self.w.flow.tail && form == Form::Block && self.live(p).last().is_some_and(|l| l.id() == child.id()) && !self.text(child).ends_with(';');
                        let used = match form { Form::If { test, .. } | Form::ElseIf { test, .. } | Form::Loop { test, .. } => self.is(p, test, child), Form::Each { source, .. } => self.is(p, source, child), _ => false };
                        taken = Some(if last || used { Taken::Someone } else { Taken::Nobody });
                    }
                    Form::Member { object, name } if promise && self.is(p, object, child) => {
                        value = false;
                        taken = Some(Taken::Someone);
                        // `f().then(g).catch(h)`
                        let mut at = i;
                        let (mut m, mut method) = (p, self.part(p, name));
                        while let Some(call) = up.get(at + 1).copied() && let Form::Call { callee, arguments } = self.w.form(call) && self.is(call, callee, m) {
                            let given = self.part(call, arguments).map_or(0, |a| self.live(a).len());
                            if self.w.flow.rescues.iter().any(|(k, n)| method.is_some_and(|x| self.text(x) == *k) && given >= *n) { caught = caught.or(Some(Sure::Yes)); }
                            let Some(next) = up.get(at + 2).copied() else { break };
                            let Form::Member { object, name } = self.w.form(next) else { break };
                            if !self.is(next, object, call) { break; }
                            (m, method, at) = (next, self.part(next, name), at + 2);
                        }
                    }
                    _ => { value = false; taken = Some(Taken::Someone); }
                }
            }
            match form {
                Form::Try { body } if self.is(p, body, child) => { if self.live(p).into_iter().any(|k| matches!(self.w.form(k), Form::Catch { .. }) && self.absorbs(k)) { caught = caught.or(Some(if with { Sure::Unseen } else { Sure::Yes })); } }
                Form::Finally | Form::Defer => always = always.or(Some(Sure::Yes)),
                Form::With { body, .. } if self.is(p, body, child) => with = true,
                Form::Function { .. } => {
                    // Called on the spot, it is as good as written there.
                    let mut k = i + 1;
                    while up.get(k).is_some_and(|x| self.w.form(*x) == Form::Pass) { k += 1; }
                    match up.get(k).map(|x| (x, self.w.form(*x))) {
                        Some((x, Form::Call { callee, .. })) if self.part(*x, callee).is_some_and(|c| c.id() == up[k - 1].id()) => {}
                        Some((_, Form::Arguments)) => {
                            let to = up.get(k + 1).and_then(|x| { let Form::Call { callee, .. } = self.w.form(*x) else { return None }; let c = self.part(*x, callee)?; let Form::Member { name, .. } = self.w.form(c) else { return None }; Some(self.text(self.part(c, name)?)) });
                            if to.is_some_and(|t| self.w.flow.finishes.contains(&t)) { always = always.or(Some(Sure::Yes)); }
                            handed = up.get(k + 1).and_then(|x| { let Form::Call { callee, .. } = self.w.form(*x) else { return None }; self.part(*x, callee) }).map(span).or(Some(span(up[k])));
                            (caught, always) = (caught.or(Some(if with { Sure::Unseen } else { Sure::Elsewhere })), always.or(Some(Sure::Elsewhere)));
                            break;
                        }
                        // One with a name is called by it. Any other goes to
                        // whoever gets the value it stands in.
                        Some((_, Form::Declare { .. } | Form::Assign { .. } | Form::Later { .. } | Form::Block | Form::Group | Form::Class { .. })) | None => break,
                        Some((x, Form::Pair { key, .. })) => { handed = self.part(*x, key).map(span); (caught, always) = (caught.or(Some(if with { Sure::Unseen } else { Sure::Elsewhere })), always.or(Some(Sure::Elsewhere))); break; }
                        Some((x, _)) => { handed = Some(Span { start: x.start_byte() as u32, end: x.start_byte() as u32 }); (caught, always) = (caught.or(Some(if with { Sure::Unseen } else { Sure::Elsewhere })), always.or(Some(Sure::Elsewhere))); break; }
                    }
                }
                _ => {}
            }
            child = p;
        }
        let caught = caught.unwrap_or(if with { Sure::Unseen } else { Sure::No });
        Fate { call: span(n), callee: span(callee), name: span(name), arguments: arguments.map(span), awaited, taken: taken.unwrap_or(Taken::Nobody), asked, returned, caught, always: always.unwrap_or(Sure::No), handed }
    }
}
