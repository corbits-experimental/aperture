//! A language's words, looked up by the numbers its parser uses.

use aperture_module_api::Vocabulary;
use aperture_module_api::flow::{Flow, Form, Part};
use aperture_module_api::tree_sitter::{Language, Node};
use std::cell::RefCell;
use std::rc::Rc;

pub(crate) struct Words { pub flow: &'static Flow, pub short: &'static [&'static str], forms: Vec<Form>, flags: Vec<u8> }
const FAILS: u8 = 1;
const LABEL: u8 = 2;
const OPTIONAL: u8 = 4;

pub(crate) fn kids<'t>(n: Node<'t>) -> Vec<Node<'t>> {
    if n.child_count() == 0 { return vec![]; }
    let mut c = n.walk();
    n.named_children(&mut c).filter(|k| !k.is_extra() || k.is_error()).collect()
}

impl Words {
    fn new(l: &Language, v: &Vocabulary) -> Words {
        let f = v.flow;
        let kinds = 0..l.node_kind_count() as u16;
        let name = |i: u16| l.node_kind_for_id(i).unwrap_or("");
        let has = |list: &[&str], i: u16| list.contains(&name(i));
        Words {
            flow: f, short: v.short_circuit,
            forms: kinds.clone().map(|i| if !l.node_kind_is_named(i) { Form::Skip } else { f.forms.iter().find(|(k, _)| k.contains(&name(i))).map_or(Form::Unknown, |x| x.1) }).collect(),
            flags: kinds.map(|i| (FAILS * has(f.fails, i) as u8) | (LABEL * has(f.labels, i) as u8) | (OPTIONAL * has(f.optional, i) as u8)).collect(),
        }
    }
    /// Building the table takes longer than reading a small file.
    pub fn of(l: &Language, v: &Vocabulary) -> Rc<Words> {
        thread_local! { static KNOWN: RefCell<Vec<(Language, *const Flow, Rc<Words>)>> = const { RefCell::new(vec![]) }; }
        KNOWN.with_borrow_mut(|k| {
            if let Some(x) = k.iter().find(|x| x.0 == *l && std::ptr::eq(x.1, v.flow)) { return x.2.clone(); }
            let w = Rc::new(Words::new(l, v));
            k.push((l.clone(), v.flow, w.clone()));
            w
        })
    }
    pub fn form(&self, n: Node) -> Form { self.forms.get(n.kind_id() as usize).copied().unwrap_or(Form::Unknown) }
    /// The parts that mean something: no comments.
    pub fn live<'t>(&self, n: Node<'t>) -> Vec<Node<'t>> { let mut k = kids(n); k.retain(|k| self.form(*k) != Form::Skip); k }
    pub fn part<'t>(&self, n: Node<'t>, p: Part) -> Option<Node<'t>> {
        match p {
            Part::Field(f) => n.child_by_field_name(f).and_then(|k| if k.is_named() { Some(k) } else { self.parts(n, p).into_iter().next() }),
            Part::Nth(i) => kids(n).into_iter().nth(i),
            Part::Kind(k) => kids(n).into_iter().find(|x| x.kind() == k),
            Part::Missing => None,
        }
    }
    pub fn parts<'t>(&self, n: Node<'t>, p: Part) -> Vec<Node<'t>> {
        match p {
            Part::Field(f) => { let mut c = n.walk(); n.children_by_field_name(f, &mut c).filter(|k| k.is_named()).collect() }
            _ => self.part(n, p).into_iter().collect(),
        }
    }
    /// What is left without parentheses and the like.
    pub fn core<'t>(&self, mut n: Node<'t>) -> Node<'t> {
        while self.form(n) == Form::Pass { match self.live(n).as_slice() { [k] => n = *k, _ => break } }
        n
    }
    fn flag(&self, n: Node, f: u8) -> bool { self.flags.get(n.kind_id() as usize).is_some_and(|x| x & f != 0) }
    pub fn fails(&self, n: Node) -> bool { self.flag(n, FAILS) }
    pub fn label(&self, n: Node) -> bool { self.flag(n, LABEL) }
    pub fn optional(&self, n: Node) -> bool { self.flag(n, OPTIONAL) }
}
