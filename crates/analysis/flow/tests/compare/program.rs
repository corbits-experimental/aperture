//! Random small programs, written out as JavaScript, Python or Go.
use aperture_model::Span;
use aperture_testkit::Rng;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lang { Js, Py, Go }
/// Numbers name variables, calls and pieces of code; each piece has a span.
#[derive(Clone, Debug)]
pub struct E { pub id: usize, pub kind: X }
#[derive(Clone, Debug)]
pub enum X {
    Text, Var(usize),
    Field(Box<E>, &'static str), Any(Box<E>, Box<E>), Maybe(Box<E>, &'static str),
    Object(Vec<(&'static str, E)>, Option<Box<E>>), List(Vec<E>),
    Plus(Box<E>, Box<E>), Not(Box<E>), Choose(Box<E>, Box<E>, Box<E>),
    And(Box<E>, Box<E>), Or(Box<E>, Box<E>), Empty(Box<E>, Box<E>),
    /// A call of unseen code.
    Call(Vec<E>), Method(Box<E>, Vec<E>),
    /// A call of a function made here.
    Run(usize), Assign(Box<T>, Box<E>),
}
#[derive(Clone, Debug)]
pub enum T { Var(usize, usize), Field(E, &'static str, usize), Any(E, E, usize) }
#[derive(Clone, Debug)]
pub enum P { Name(usize, usize), Default(Box<P>, E), Parts(Vec<(&'static str, P)>), List(Vec<P>) }
#[derive(Clone, Debug)]
pub enum S {
    Do(E), Let(P, E), Set(T, E), Add(T, E), Delete(E, &'static str),
    If(E, Vec<S>, Vec<S>), While(Option<usize>, Option<E>, Vec<S>), DoWhile(Vec<S>, E), For(Option<usize>, P, E, Vec<S>),
    Switch(E, Vec<(Option<E>, Vec<S>)>), Break(Option<usize>), Continue(Option<usize>),
    Return(Option<E>), Throw(E), Try(Vec<S>, Option<(usize, usize, Vec<S>)>, Option<Vec<S>>), Block(Vec<S>),
    Closure(usize, Vec<S>), Defer(E),
}
pub struct Program { pub src: String, pub spans: Vec<Span>, pub body: Vec<S>, pub given: Vec<(usize, usize)>, pub text: Lang, /// Pieces that are calls.
    pub calls: Vec<usize> }

pub struct Make<'a> {
    r: &'a mut Rng, lang: Lang, values: bool, ids: usize, names: usize, seen: Vec<usize>, functions: Vec<usize>,
    loops: Vec<Option<usize>>, breaks: usize, left: i32, inner: bool,
}
const NAMES: [&str; 3] = ["a", "b", "c"];

impl Make<'_> {
    pub fn program(r: &mut Rng, lang: Lang, values: bool, size: i32) -> Program {
        let mut m = Make { r, lang, values, ids: 0, names: 0, seen: vec![], functions: vec![], loops: vec![], breaks: 0, left: size, inner: false };
        let given: Vec<(usize, usize)> = (0..2).map(|_| { let v = m.name(); m.seen.push(v); (v, m.id()) }).collect();
        let body = m.block(0);
        let mut w = Write { s: String::new(), spans: vec![Span { start: 0, end: 0 }; m.ids], lang, calls: vec![] };
        w.program(&given, &body);
        Program { src: w.s, spans: w.spans, body, given, text: lang, calls: w.calls }
    }
    fn id(&mut self) -> usize { self.ids += 1; self.ids - 1 }
    fn name(&mut self) -> usize { self.names += 1; self.names - 1 }
    fn one_in(&mut self, n: usize) -> bool { self.r.below(n) == 0 }
    fn field(&mut self) -> &'static str { NAMES[self.r.below(2)] }
    fn e(&mut self, kind: X) -> E { E { id: self.id(), kind } }
    fn boxed(&mut self, d: u32) -> Box<E> { Box::new(self.expr(d)) }
    fn var(&mut self) -> E { let v = self.seen[self.r.below(self.seen.len())]; self.e(X::Var(v)) }
    fn call(&mut self) -> E { self.e(X::Call(vec![])) }

    fn expr(&mut self, d: u32) -> E {
        if !self.values { return match self.r.below(if d > 1 { 1 } else { 7 }) {
            3 if self.lang != Lang::Go => { let (a, b, c) = (self.test(d + 1), self.boxed(d + 1), self.boxed(d + 1)); self.e(X::Choose(Box::new(a), b, c)) }
            4 => { let a = vec![self.expr(d + 1), self.expr(d + 1)]; self.e(X::Call(a)) }
            5 if self.lang == Lang::Js => { let (a, b) = (self.boxed(d + 1), self.boxed(d + 1)); self.e(X::Empty(a, b)) }
            6 if self.lang != Lang::Go => { let (a, b) = (self.boxed(d + 1), self.boxed(d + 1)); self.e(X::And(a, b)) }
            _ => self.call(),
        } }
        let js = self.lang == Lang::Js;
        match self.r.below(if d > 2 { 6 } else { 24 }) {
            0 | 1 => self.e(X::Text),
            2..=5 => self.var(),
            6..=8 => { let (o, f) = (self.boxed(d + 1), self.field()); self.e(X::Field(o, f)) }
            9 => { let (o, i) = (self.boxed(d + 1), self.boxed(d + 2)); self.e(X::Any(o, i)) }
            10 if js => { let (o, f) = (self.boxed(d + 1), self.field()); self.e(X::Maybe(o, f)) }
            11..=13 => {
                let n = self.r.below(3);
                let parts = NAMES[..n].iter().map(|f| (*f, self.expr(d + 1))).collect();
                let rest = if self.one_in(5) { Some(self.boxed(d + 1)) } else { None };
                self.e(X::Object(parts, rest))
            }
            14 if js => { let l = (0..self.r.below(3)).map(|_| self.expr(d + 1)).collect(); self.e(X::List(l)) }
            15 => { let (a, b) = (self.boxed(d + 1), self.boxed(d + 1)); self.e(X::Plus(a, b)) }
            16 => { let (a, b, c) = (self.test(d + 1), self.boxed(d + 1), self.boxed(d + 1)); self.e(X::Choose(Box::new(a), b, c)) }
            17 => { let (a, b) = (self.boxed(d + 1), self.boxed(d + 1)); let k = match self.r.below(if js { 3 } else { 2 }) { 0 => X::And(a, b), 1 => X::Or(a, b), _ => X::Empty(a, b) }; self.e(k) }
            18 | 19 => { let l = (0..self.r.below(3)).map(|_| self.expr(d + 1)).collect(); self.e(X::Call(l)) }
            20 => { let o = self.boxed(d + 1); let l = (0..self.r.below(2)).map(|_| self.expr(d + 1)).collect(); self.e(X::Method(o, l)) }
            21 if !self.functions.is_empty() => { let f = self.functions[self.r.below(self.functions.len())]; self.e(X::Run(f)) }
            22 if js => { let (t, v) = (self.target(d + 1), self.boxed(d + 1)); self.e(X::Assign(Box::new(t), v)) }
            _ => self.var(),
        }
    }
    fn test(&mut self, d: u32) -> E {
        match self.r.below(if d > 2 { 3 } else { 6 }) {
            3 => { let a = Box::new(self.test(d + 1)); self.e(X::Not(a)) }
            4 => { let (a, b) = (Box::new(self.test(d + 1)), Box::new(self.test(d + 1))); self.e(X::And(a, b)) }
            5 => { let (a, b) = (Box::new(self.test(d + 1)), Box::new(self.test(d + 1))); self.e(X::Or(a, b)) }
            2 if self.values => self.var(),
            _ => self.call(),
        }
    }
    fn target(&mut self, d: u32) -> T {
        match self.r.below(5) {
            0 | 1 => { let v = self.seen[self.r.below(self.seen.len())]; T::Var(v, self.id()) }
            4 => T::Any(self.var(), self.expr(d + 1), self.id()),
            _ => T::Field(if self.one_in(3) { self.expr(d + 1) } else { self.var() }, self.field(), self.id()),
        }
    }
    fn pattern(&mut self, d: u32) -> P {
        if self.lang == Lang::Js && d < 2 { match self.r.below(8) {
            0 => return P::Parts(NAMES[..1 + self.r.below(2)].iter().map(|f| (*f, self.pattern(d + 1))).collect()),
            1 => return P::List((0..1 + self.r.below(2)).map(|_| self.pattern(d + 1)).collect()),
            2 if d > 0 => { let e = self.expr(2); return P::Default(Box::new(self.pattern(2)), e); }
            _ => {}
        } }
        let v = self.name();
        self.seen.push(v);
        P::Name(v, self.id())
    }
    fn block(&mut self, d: u32) -> Vec<S> {
        let (seen, functions) = (self.seen.len(), self.functions.len());
        let mut out = vec![];
        for _ in 0..1 + self.r.below(4) { if self.left <= 0 && !out.is_empty() { break; } out.push(self.stmt(d)); }
        // Names from a block that was left may be unset in Python.
        self.seen.truncate(seen);
        self.functions.truncate(functions);
        out
    }
    fn in_loop(&mut self, label: Option<usize>, d: u32) -> Vec<S> {
        self.loops.push(label);
        let b = std::mem::replace(&mut self.breaks, 1);
        let out = self.block(d + 1);
        self.breaks = b;
        self.loops.pop();
        out
    }
    fn label(&mut self) -> Option<usize> { (self.lang != Lang::Py && self.one_in(3)).then(|| self.name()) }
    fn stmt(&mut self, d: u32) -> S {
        self.left -= 1;
        let (js, py, go) = (self.lang == Lang::Js, self.lang == Lang::Py, self.lang == Lang::Go);
        let deep = d > 3 || self.left <= 0;
        if self.values && !self.one_in(3) || deep && !self.one_in(3) {
            if !self.values { let e = self.expr(0); return S::Do(if let X::Call(_) = e.kind { e } else { self.call() }); }
            return match self.r.below(9) {
                0..=2 => { let e = self.expr(0); S::Let(self.pattern(0), e) }
                3..=5 => { let t = self.target(0); S::Set(t, self.expr(0)) }
                6 => { let t = self.target(0); S::Add(t, self.expr(0)) }
                7 if self.one_in(3) => S::Delete(self.var(), self.field()),
                _ => { let e = self.expr(1); let l = vec![e]; S::Do(self.e(X::Call(l))) }
            };
        }
        match self.r.below(if deep { 6 } else { 19 }) {
            0 | 1 if self.breaks > 0 => { let l = self.outer(false); S::Break(l) }
            2 | 3 if !self.loops.is_empty() => { let l = self.outer(true); S::Continue(l) }
            4 => S::Return(if self.values || self.one_in(2) { Some(self.expr(1)) } else { None }),
            5 => S::Throw(self.expr(1)),
            6..=8 => { let t = self.test(0); let a = self.block(d + 1); let b = if self.one_in(2) { self.block(d + 1) } else { vec![] }; S::If(t, a, b) }
            9 => { let t = self.test(0); let l = self.label(); S::While(l, Some(t), self.in_loop(l, d)) }
            10 if self.one_in(2) => { let l = self.label(); S::While(l, None, self.in_loop(l, d)) }
            11 if js => { let b = self.in_loop(None, d); S::DoWhile(b, self.test(0)) }
            12 | 10 => {
                let (l, e) = (self.label(), self.expr(1));
                let n = self.seen.len();
                let p = if self.values { let mut p = self.pattern(1); while let P::Default(q, _) = p { p = *q; } p } else { P::Name(self.name(), self.id()) };
                let b = self.in_loop(l, d);
                self.seen.truncate(n);
                S::For(l, p, e, b)
            }
            13 if !py => {
                let e = self.expr(1);
                let b = std::mem::replace(&mut self.breaks, 1);
                let n = 1 + self.r.below(3);
                let other = self.r.below(n + 2);
                let c = (0..n).map(|i| { let t = if i == other { None } else { Some(self.call()) }; (t, self.block(d + 1)) }).collect();
                self.breaks = b;
                S::Switch(e, c)
            }
            14 | 15 if !go => {
                let body = self.block(d + 1);
                let catch = if self.one_in(4) { None } else { let (v, i) = (self.name(), self.id()); self.seen.push(v); let b = self.block(d + 1); self.seen.pop(); Some((v, i, b)) };
                let last = if catch.is_none() || self.one_in(3) { Some(self.block(d + 1)) } else { None };
                S::Try(body, catch, last)
            }
            14 | 15 if !self.inner => S::Defer(self.call()),
            16 if !py => S::Block(self.block(d + 1)),
            17 | 18 if !self.inner => {
                let v = self.name();
                self.inner = true;
                let (loops, breaks) = (std::mem::take(&mut self.loops), std::mem::take(&mut self.breaks));
                let b = self.block(d + 1);
                (self.loops, self.breaks, self.inner) = (loops, breaks, false);
                self.functions.push(v);
                S::Closure(v, b)
            }
            _ => { let e = self.expr(1); let l = vec![e]; S::Do(self.e(X::Call(l))) }
        }
    }
    fn outer(&mut self, only_loops: bool) -> Option<usize> {
        let l: Vec<usize> = self.loops.iter().flatten().copied().collect();
        if l.is_empty() || self.one_in(2) && (self.breaks > 0 || only_loops) { None } else { Some(l[self.r.below(l.len())]) }
    }
}

struct Write { s: String, spans: Vec<Span>, lang: Lang, calls: Vec<usize> }
impl Write {
    fn add(&mut self, s: &str) { self.s.push_str(s); }
    fn at(&mut self, id: usize, f: impl FnOnce(&mut Self)) { let start = self.s.len() as u32; f(self); self.spans[id] = Span { start, end: self.s.len() as u32 }; }
    fn list(&mut self, l: &[E]) { for (i, e) in l.iter().enumerate() { if i > 0 { self.add(", "); } self.e(e); } }
    fn inner(&mut self, e: &E) {
        let plain = matches!(e.kind, X::Text | X::Var(_) | X::Field(..) | X::Any(..) | X::Call(_) | X::Method(..) | X::Run(_));
        if plain { self.e(e); } else { self.add("("); self.e(e); self.add(")"); }
    }
    fn two(&mut self, a: &E, op: &str, b: &E) { self.inner(a); self.add(op); self.inner(b); }
    fn e(&mut self, e: &E) {
        let id = e.id;
        let py = self.lang == Lang::Py;
        if matches!(e.kind, X::Call(_) | X::Method(..) | X::Run(_)) { self.calls.push(id); }
        self.at(id, |w| match &e.kind {
            X::Text => w.add(&format!("\"t{id}\"")),
            X::Var(v) => w.add(&format!("v{v}")),
            X::Field(o, f) => { w.inner(o); w.add(&format!(".{f}")); }
            X::Maybe(o, f) => { w.inner(o); w.add(&format!("?.{f}")); }
            X::Any(o, i) => { w.inner(o); w.add("["); w.e(i); w.add("]"); }
            X::Object(p, rest) if py => {
                // `new(a=…)` would be a call; a class of the language is not needed for fields.
                w.add("{");
                if let Some(r) = rest { w.add("**"); w.inner(r); w.add(", "); }
                for (f, e) in p { w.add(&format!("\"{f}\": ")); w.e(e); w.add(", "); }
                w.add("}");
            }
            X::Object(p, rest) => {
                w.add("{ ");
                if let Some(r) = rest { w.add("..."); w.inner(r); w.add(", "); }
                for (f, e) in p { w.add(&format!("{f}: ")); w.inner(e); w.add(", "); }
                w.add("}");
            }
            X::List(l) => { w.add("["); for (i, e) in l.iter().enumerate() { if i > 0 { w.add(", "); } w.inner(e); } w.add("]"); }
            X::Plus(a, b) => w.two(a, " + ", b),
            X::Not(a) => { w.add(if py { "not " } else { "!" }); w.inner(a); }
            X::Choose(c, a, b) if py => { w.inner(a); w.add(" if "); w.inner(c); w.add(" else "); w.inner(b); }
            X::Choose(c, a, b) => { w.inner(c); w.add(" ? "); w.inner(a); w.add(" : "); w.inner(b); }
            X::And(a, b) => w.two(a, if py { " and " } else { " && " }, b),
            X::Or(a, b) => w.two(a, if py { " or " } else { " || " }, b),
            X::Empty(a, b) => w.two(a, " ?? ", b),
            X::Call(l) => { w.add(&format!("k{id}(")); w.list(l); w.add(")"); }
            X::Method(o, l) => { w.inner(o); w.add(&format!(".m{id}(")); w.list(l); w.add(")"); }
            X::Run(f) => w.add(&format!("v{f}()")),
            X::Assign(t, e) => { w.t(t); w.add(" = "); w.inner(e); }
        });
    }
    fn t(&mut self, t: &T) {
        match t {
            T::Var(v, id) => self.at(*id, |w| w.add(&format!("v{v}"))),
            T::Field(o, f, id) => self.at(*id, |w| { w.inner(o); w.add(&format!(".{f}")); }),
            T::Any(o, i, id) => self.at(*id, |w| { w.inner(o); w.add("["); w.e(i); w.add("]"); }),
        }
    }
    fn p(&mut self, p: &P) {
        match p {
            P::Name(v, id) => self.at(*id, |w| w.add(&format!("v{v}"))),
            P::Default(p, e) => { self.p(p); self.add(" = "); self.inner(e); }
            P::Parts(l) => { self.add("{ "); for (f, p) in l { self.add(&format!("{f}: ")); self.p(p); self.add(", "); } self.add("}"); }
            P::List(l) => { self.add("["); for p in l { self.p(p); self.add(", "); } self.add("]"); }
        }
    }
    fn line(&mut self, d: usize) { self.add("\n"); for _ in 0..d { self.add("  "); } }
    fn block(&mut self, b: &[S], d: usize) {
        if self.lang == Lang::Py { self.add(":"); for s in b { self.line(d + 1); self.s(s, d + 1); } if b.is_empty() { self.add(" pass"); } return; }
        self.add(" {");
        for s in b { self.line(d + 1); self.s(s, d + 1); }
        self.line(d);
        self.add("}");
    }
    /// `(test)` where the language wants it.
    fn head(&mut self, e: &E) { if self.lang == Lang::Js { self.add("("); self.e(e); self.add(")"); } else { self.e(e); } }
    fn s(&mut self, s: &S, d: usize) {
        let (js, py, go) = (self.lang == Lang::Js, self.lang == Lang::Py, self.lang == Lang::Go);
        if let S::While(Some(l), ..) | S::For(Some(l), ..) = s { self.add(&format!("l{l}: ")); }
        match s {
            S::Do(e) => self.e(e),
            S::Let(p, e) => { if js { self.add("let "); } self.p(p); self.add(if go { " := " } else { " = " }); self.inner(e); }
            S::Set(t, e) => { self.t(t); self.add(" = "); self.inner(e); }
            S::Add(t, e) => { self.t(t); self.add(" += "); self.inner(e); }
            S::Delete(e, f) => { self.add(if py { "del " } else { "delete " }); self.e(e); self.add(&format!(".{f}")); }
            S::If(t, a, b) => {
                self.add("if ");
                self.head(t);
                self.block(a, d);
                if !b.is_empty() { if py { self.line(d); } else { self.add(" "); } self.add("else"); self.block(b, d); }
            }
            S::While(_, t, b) => {
                self.add(if go { "for " } else { "while " });
                match t { Some(t) => self.head(t), None => self.add(if py { "True" } else if js { "(true)" } else { "" }) }
                self.block(b, d);
            }
            S::DoWhile(b, t) => { self.add("do"); self.block(b, d); self.add(" while "); self.head(t); }
            S::For(_, p, e, b) => {
                self.add(if js { "for (let " } else if go { "for _, " } else { "for " });
                self.p(p);
                self.add(if js { " of " } else if go { " := range " } else { " in " });
                self.inner(e);
                if js { self.add(")"); }
                self.block(b, d);
            }
            S::Switch(e, cases) => {
                self.add("switch ");
                self.head(e);
                self.add(" {");
                for (t, b) in cases {
                    self.line(d + 1);
                    match t { Some(t) => { self.add("case "); self.e(t); self.add(":"); } None => self.add("default:") }
                    for s in b { self.line(d + 2); self.s(s, d + 2); }
                }
                self.line(d);
                self.add("}");
            }
            S::Break(l) => { self.add("break"); if let Some(l) = l { self.add(&format!(" l{l}")); } }
            S::Continue(l) => { self.add("continue"); if let Some(l) = l { self.add(&format!(" l{l}")); } }
            S::Return(e) => { self.add("return"); if let Some(e) = e { self.add(" "); self.inner(e); } }
            S::Throw(e) if go => { self.add("panic("); self.e(e); self.add(")"); }
            S::Throw(e) => { self.add(if py { "raise " } else { "throw " }); self.inner(e); }
            S::Try(b, c, f) => {
                self.add("try");
                self.block(b, d);
                if let Some((v, id, b)) = c {
                    if py { self.line(d); self.add("except Exception as "); } else { self.add(" catch ("); }
                    self.at(*id, |w| w.add(&format!("v{v}")));
                    if js { self.add(")"); }
                    self.block(b, d);
                }
                if let Some(b) = f { if py { self.line(d); } else { self.add(" "); } self.add("finally"); self.block(b, d); }
            }
            S::Block(b) => self.block(b, d),
            S::Closure(v, b) => {
                self.add(&match self.lang { Lang::Js => format!("const v{v} = () =>"), Lang::Py => format!("def v{v}()"), Lang::Go => format!("v{v} := func()") });
                if py {
                    // Assigning makes a name local unless said otherwise.
                    let (mut set, mut own) = (vec![], vec![]);
                    assigned(b, &mut set, &mut own);
                    set.retain(|v| !own.contains(v));
                    set.sort_unstable();
                    set.dedup();
                    if !set.is_empty() {
                        self.add(":");
                        self.line(d + 1);
                        self.add(&format!("nonlocal {}", set.iter().map(|v| format!("v{v}")).collect::<Vec<_>>().join(", ")));
                        for s in b { self.line(d + 1); self.s(s, d + 1); }
                        return;
                    }
                }
                self.block(b, d);
            }
            S::Defer(e) => { self.add("defer "); self.e(e); }
        }
        if js && !matches!(s, S::If(..) | S::While(..) | S::For(..) | S::Switch(..) | S::Try(..) | S::Block(_)) { self.add(";"); }
    }
    fn program(&mut self, given: &[(usize, usize)], b: &[S]) {
        self.add(match self.lang { Lang::Js => "function f(", Lang::Py => "def f(", Lang::Go => "package m\nfunc f(" });
        for (i, (v, id)) in given.iter().enumerate() { if i > 0 { self.add(", "); } self.at(*id, |w| w.add(&format!("v{v}"))); if self.lang == Lang::Go { self.add(" T"); } }
        self.add(")");
        self.block(b, 0);
        self.add("\n");
    }
}
fn assigned(b: &[S], set: &mut Vec<usize>, own: &mut Vec<usize>) {
    for s in b { match s {
        S::Set(T::Var(v, _), _) | S::Add(T::Var(v, _), _) => set.push(*v),
        S::Let(P::Name(v, _), _) | S::For(_, P::Name(v, _), _, _) => own.push(*v),
        S::Try(_, Some((v, _, _)), _) => own.push(*v),
        S::Closure(v, _) => own.push(*v),
        _ => {}
    } }
    for s in b { match s {
        S::If(_, a, b) => { assigned(a, set, own); assigned(b, set, own); }
        S::While(_, _, b) | S::DoWhile(b, _) | S::For(_, _, _, b) | S::Block(b) => assigned(b, set, own),
        S::Switch(_, c) => for c in c { assigned(&c.1, set, own); },
        S::Try(a, c, f) => {
            assigned(a, set, own);
            if let Some(c) = c { assigned(&c.2, set, own); }
            if let Some(f) = f { assigned(f, set, own); } }
        _ => {}
    } }
}
