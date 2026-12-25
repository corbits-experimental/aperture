//! Expressions: what they evaluate, in which order, and what they give.

use super::*;

impl<'a> Build<'a> {
    pub(super) fn can_fail(&self, n: Syn) -> bool { self.w.fails(n) && !self.w.flow.safe.contains(&self.operator(n)) }
    /// Does running it make a node of its own?
    pub(super) fn has_node(&self, n: Syn) -> bool {
        match self.form(n) {
            Form::Function { named: Named::Here, .. } => true,
            Form::Skip | Form::Constant | Form::Name | Form::Dotted | Form::Pass | Form::Operate | Form::Build { .. } | Form::Typed { .. } | Form::Pair { .. } | Form::Shorthand | Form::Spread | Form::Fill | Form::Every | Form::Member { .. } | Form::Element { .. }
                | Form::Slice | Form::Reference { .. } | Form::Function { .. } | Form::Later { .. } | Form::Default { .. } | Form::Parameter { .. } | Form::Arguments => false,
            Form::Binary { .. } => self.w.short.contains(&self.operator(n)),
            _ => true,
        }
    }
    /// Run a statement, or an expression where it stands alone.
    pub(super) fn run(&mut self, n: Syn) -> u32 {
        let c = self.core(n);
        let dull = self.form(c) == Form::Constant && c.id() != n.id() || self.form(c) == Form::Skip || matches!(self.form(c), Form::Function { named: Named::Block, .. });
        if self.form(c) == Form::Pass && c.id() == n.id() || self.live(n).len() > 1 && self.form(n) == Form::Pass { let mut v = NONE; for k in self.live(n) { v = self.run(k); } return v; }
        let before = self.b.seen.len();
        let v = self.eval(n);
        self.b.seen.truncate(before);
        if !dull && !self.has_node(c) || !self.b.waiting.is_empty() || self.b.fails { let s = self.span(c); self.settle(s, NodeKind::Step); }
        v
    }
    pub(super) fn eval(&mut self, n: Syn) -> u32 {
        self.depth += 1;
        let v = if self.depth > self.bounds.nesting { self.unknown(n, Why::Deep) } else if n.is_error() { self.unknown(n, Why::Syntax) } else if n.is_missing() { let s = self.span(n); self.gap(Why::Syntax, s); NONE } else if n.has_error() && self.broken(n) { self.unknown(n, Why::Syntax) } else { let v = self.form_of(n); if self.can_fail(n) && !self.has_node(n) { self.b.fails = true; } v };
        self.depth -= 1;
        v
    }
    /// Some of the node's own text could not be read. Code with statements or
    /// functions in it is still worth following, apart from that text.
    pub(super) fn broken(&mut self, n: Syn) -> bool {
        if matches!(self.form(n), Form::Block | Form::Group) { return false; }
        let bad: Vec<Syn> = self.kids(n).into_iter().filter(|k| k.is_error()).collect();
        if bad.is_empty() { return false; }
        let mut todo = self.kids(n);
        while let Some(k) = todo.pop() { if matches!(self.form(k), Form::Block | Form::Function { .. } | Form::Class { .. }) { for b in bad { self.unknown(b, Why::Syntax); } return false; } todo.extend(self.kids(k)); }
        true
    }
    pub(super) fn form_of(&mut self, n: Syn) -> u32 {
        if self.can_fail(n) { self.b.fails = true; }
        let form = self.form(n);
        match form {
            Form::Skip => NONE,
            Form::Constant => { let p = self.put(n); self.plain.push(p); p }
            Form::Name => self.name_read(n),
            Form::Shorthand => { let t = self.live(n); if let [k] = t[..] { self.eval(k) } else { self.name_read(n) } }
            Form::Dotted => { let k = self.kids(n); let p = self.put(n); if let Some(k) = k.first() { let v = self.eval(*k); self.link(v, p, if k.id() == n.id() { How::Same } else { How::Operator }, 0, true); } p }
            Form::Pass | Form::Default { .. } | Form::Parameter { .. } => {
                let k = self.live(n);
                if k.is_empty() { return if form == Form::Pass { self.put(n) } else { NONE }; }
                let mut v = NONE;
                for k in k { let x = self.eval(k); if x != NONE { v = x; } }
                if v == NONE { return NONE; }
                let p = self.put(n);
                self.same(v, p);
                p
            }
            Form::Operate => self.operate(n),
            Form::Binary { left, right } => self.binary(n, left, right),
            Form::All | Form::Matches { .. } => { let (t, f, v) = self.test(n); self.b.ends = t; self.b.ends.extend(f); v }
            Form::Typed { name, body } => {
                let p = self.put(n);
                if let Some(b) = self.part(n, body) {
                    // `map[string]map[string]T{…}`: two levels of keys, then names.
                    let levels = std::iter::successors(self.part(n, name), |t| t.child_by_field_name("value")).take_while(|t| self.w.flow.keyed.contains(&t.kind())).count() as u32;
                    let keyed = std::mem::replace(&mut self.keyed, levels);
                    let v = self.eval(b);
                    self.keyed = keyed;
                    self.same(v, p);
                    return p;
                }
                let skip = self.part(n, name).map(|k| k.id());
                self.build(n, p, skip);
                p
            }
            Form::Build { .. } | Form::Pair { .. } | Form::Arguments => { let p = self.put(n); self.build(n, p, None); p }
            Form::Spread | Form::Fill => { let p = self.put(n); for k in self.live(n) { let v = self.eval(k); self.link(v, p, How::Spread, 0, false); } p }
            Form::Every => { let k = self.live(n); let v = k.first().map_or(NONE, |k| self.eval(*k)); let s = self.span(n); if k.len() > 1 { self.node(s, NodeKind::Step); for k in &k[1..] { self.bind(*k, v, How::Same, 0, true, self.usual()); } } v }
            Form::Member { .. } | Form::Element { .. } | Form::Call { .. } => {
                // `a?.b.c()` is skipped as a whole.
                let mut skipped = vec![];
                let v = self.chain(n, &mut skipped);
                if !skipped.is_empty() { let s = self.span(n); if !self.b.waiting.is_empty() || self.b.fails { self.settle(s, NodeKind::Step); } self.b.ends.extend(skipped); }
                v
            }
            Form::Slice => {
                let k = self.live(n);
                let p = self.put(n);
                for (i, k) in k.iter().enumerate() { let v = self.eval(*k); if i == 0 { self.link(v, p, How::Spread, 0, false); } else { self.link(v, p, How::Operator, 0, true); } }
                p
            }
            Form::Reference { value, mutable } => {
                let Some(k) = self.part(n, value) else { return NONE };
                let v = self.eval(k);
                if self.part(n, mutable).is_some() { self.point(k); }
                let p = self.put(n);
                self.same(v, p);
                p
            }
            Form::Macro { name, body } => self.expand(n, name, body),
            Form::Assign { target, value } => self.assign(n, target, value),
            Form::Put { object, value } => {
                let Some(o) = self.part(n, object) else { return NONE };
                let to = self.eval(o);
                let v = self.part(n, value).map_or(NONE, |k| self.eval(k));
                let s = self.span(n);
                self.node(s, NodeKind::Step);
                let p = self.place(s);
                self.same(v, p);
                let root = self.root(o);
                self.put_in(p, to, root, ANY, s);
                p
            }
            Form::Update(t) => {
                let Some(t) = self.part(n, t) else { return NONE };
                self.prepare(t);
                let old = self.current(t);
                let s = self.span(n);
                let p = self.place(s);
                self.node(s, NodeKind::Step);
                self.link(old, p, How::Operator, 0, true);
                self.bind(t, p, How::Same, 0, true, Mode::Set);
                p
            }
            Form::Declarations(_) => { for k in self.live(n) { self.run(k); } NONE }
            Form::Declare { target, value, otherwise, .. } => { self.declaration(n, target, value, otherwise); NONE }
            Form::Elsewhere { .. } => NONE,
            Form::Block => {
                self.open();
                self.hoist(n);
                let labels = self.label(n);
                if let Some(l) = labels { self.b.frames.push(Frame::Leave { labels: vec![l], any: false, breaks: vec![], falls: vec![], values: vec![] }); }
                let k = self.live(n);
                let v = self.steps(&k);
                self.close();
                if labels.is_none() { return v; }
                let Some(Frame::Leave { breaks, values, .. }) = self.b.frames.pop() else { return v };
                self.b.ends.extend(breaks);
                self.either(n, values.into_iter().map(|v| v.0).chain([v]))
            }
            Form::Group if self.w.flow.decorated.is_some_and(|d| d.0 == n.kind()) => { self.decorated(n); NONE }
            Form::Group => { let k = self.live(n); self.steps(&k) }
            Form::If { init, test, then, otherwise } => {
                self.open();
                if let Some(i) = self.part(n, init) { self.run(i); }
                self.open();
                let no = match self.part(n, test) { Some(t) => { let (yes, no, _) = self.test(t); self.b.ends = yes; no } None => vec![] };
                let mut values = vec![self.part(n, then).map_or(NONE, |k| self.run(k))];
                if let Some(k) = self.part(n, then) { self.arm(k); }
                self.close();
                let mut after = std::mem::replace(&mut self.b.ends, no);
                for k in self.parts(n, otherwise) {
                    if let Form::ElseIf { test, then } = self.form(k) {
                        let Some(t) = self.part(k, test) else { continue };
                        let (yes, no, _) = self.test(t);
                        self.b.ends = yes;
                        if let Some(b) = self.part(k, then) { self.run(b); self.arm(b); }
                        after.append(&mut self.b.ends);
                        self.b.ends = no;
                    } else { values.push(self.run(k)); self.arm(k); }
                }
                self.close();
                self.b.ends.append(&mut after);
                self.either(n, values.into_iter())
            }
            Form::ElseIf { .. } => { let k = self.live(n); self.steps(&k) }
            Form::Loop { init, test, step, body, otherwise, body_first } => self.repeat(n, init, test, step, body, otherwise, body_first),
            Form::Each { body, otherwise, .. } => self.each(n, n, body, otherwise),
            Form::Comprehension { body } => self.comprehension(n, body),
            Form::Switch { init, subject, alias, body, cases } => self.switch(n, init, subject, alias, body, cases),
            Form::Otherwise | Form::Finally | Form::Catch { .. } | Form::Case { .. } => { let k = self.live(n); self.steps(&k) }
            Form::Try { body } => { self.attempt(n, body); NONE }
            Form::With { items, body } => { self.with(n, items, body); NONE }
            Form::Return => {
                let mut given = vec![];
                for k in self.live(n) {
                    let list = if self.form(k) == (Form::Build { list: true }) { self.live(k) } else { vec![k] };
                    // Of several, whoever calls takes each by its number.
                    let all = if list.len() > 1 { self.put(k) } else { NONE };
                    for (i, k) in list.into_iter().enumerate() {
                        let v = self.eval(k);
                        if v == NONE { continue; }
                        given.push((v, self.span(k)));
                        if all == NONE { self.b.results.push((v, true)); } else { let i = self.number(i); let i = self.path(&[i]); self.link(v, all, How::Write, i, true); }
                    }
                    if all != NONE { self.b.results.push((all, true)); }
                }
                let s = self.span(n);
                self.node(s, NodeKind::Step);
                for (i, (var, _)) in self.b.gives.clone().into_iter().enumerate() {
                    let Some((v, at)) = given.get(i).or(given.first()).copied() else { break };
                    let p = self.place(at);
                    if given.len() > 1 || self.b.gives.len() == 1 { self.same(v, p); } else { let i = self.number(i); let i = self.path(&[i]); self.link(v, p, How::Read, i, true); }
                    self.set(var, p, at, true);
                }
                self.leave(Jump::Return, vec![]);
                NONE
            }
            Form::Throw => {
                let mut values = vec![];
                for (i, k) in self.live(n).into_iter().enumerate() { let v = self.eval(k); if i == 0 && v != NONE { values.push((v, true)); } }
                let s = self.span(n);
                self.b.fails = false;
                self.node(s, NodeKind::Step);
                self.leave(Jump::Fail, values);
                NONE
            }
            Form::Break | Form::Continue => {
                let label = self.label(n);
                let mut values = vec![];
                for k in self.live(n) { if !self.w.label(k) { let v = self.eval(k); values.push((v, true)); } }
                let s = self.span(n);
                self.node(s, NodeKind::Step);
                let go_on = form == Form::Continue;
                let to = self.b.frames.iter().rposition(|f| match (f, label) {
                    (Frame::Loop { labels, .. }, Some(l)) => labels.contains(&l),
                    (Frame::Leave { labels, .. }, Some(l)) => !go_on && labels.contains(&l),
                    (Frame::Loop { .. }, None) => true,
                    (Frame::Leave { any, .. }, None) => !go_on && *any,
                    _ => false,
                });
                match to {
                    Some(i) => self.leave(if go_on { Jump::Continue(i) } else { Jump::Break(i) }, values),
                    None => { self.gap(Why::Syntax, s); for e in &mut self.b.ends { e.certain = false; } }
                }
                NONE
            }
            Form::Goto => {
                let s = self.span(n);
                self.node(s, NodeKind::Step);
                let ends = std::mem::take(&mut self.b.ends);
                if let Some(l) = self.label(n) { self.b.gotos.push((ends, l)); }
                NONE
            }
            Form::Fallthrough => {
                let s = self.span(n);
                self.node(s, NodeKind::Step);
                let ends = std::mem::take(&mut self.b.ends);
                if let Some(Frame::Leave { falls, .. }) = self.b.frames.iter_mut().rev().find(|f| matches!(f, Frame::Leave { any: true, .. })) { falls.extend(ends); }
                NONE
            }
            Form::Await => {
                let v = self.live(n).first().map_or(NONE, |k| self.eval(*k));
                let s = self.span(n);
                let p = self.place(s);
                self.b.fails = false;
                self.node(s, NodeKind::Step);
                let ends = self.b.ends.iter().map(|e| End { certain: false, early: true, ..*e }).collect();
                self.jump(Jump::Fail, ends, vec![(v, false)]);
                self.same(v, p);
                p
            }
            Form::Yield => {
                for k in self.live(n) { let v = self.eval(k); if v != NONE { self.b.results.push((v, true)); } }
                let s = self.span(n);
                let p = self.place(s);
                self.b.fails = true;
                self.node(s, NodeKind::Step);
                // Whoever reads the values may stop asking for more.
                let ends: Ends = self.b.ends.iter().map(|e| End { certain: false, ..*e }).collect();
                self.jump(Jump::Return, ends, vec![]);
                self.outside.push(p);
                p
            }
            Form::Propagate => {
                let v = self.live(n).first().map_or(NONE, |k| self.eval(*k));
                let s = self.span(n);
                let p = self.place(s);
                self.node(s, NodeKind::Test);
                self.same(v, p);
                if v != NONE { self.b.results.push((v, false)); }
                let ends = self.b.ends.clone();
                self.jump(Jump::Return, ends, vec![]);
                p
            }
            Form::Defer => {
                let s = self.span(n);
                let call = self.live(n).first().map(|k| self.core(*k));
                let called = match call { Some(k) if matches!(self.form(k), Form::Call { .. }) => { let mut skipped = vec![]; Some(self.called(k, &mut skipped)) } Some(k) => { self.eval(k); None } None => None };
                let at = self.node(s, NodeKind::Step);
                if let Some(c) = called { self.b.defers.push((at, c)); }
                NONE
            }
            Form::Label { name, body } => {
                let from = self.count();
                let label = self.part(n, name).map(|k| self.text(k));
                let inner = self.part(n, body);
                let takes = inner.is_some_and(|b| matches!(self.form(b), Form::Loop { .. } | Form::Each { .. } | Form::Switch { .. } | Form::Label { .. }));
                if let Some(l) = label { if takes { self.b.labels.push(l); } else { self.b.frames.push(Frame::Leave { labels: vec![l], any: false, breaks: vec![], falls: vec![], values: vec![] }); } }
                // A place to jump to must exist, whatever follows.
                if !takes && !self.b.waiting.is_empty() || inner.is_none_or(|b| self.live(b).is_empty()) { let s = self.span(n); self.node(s, NodeKind::Step); }
                if let Some(b) = inner { self.run(b); }
                if self.count() == from { let s = self.span(n); self.node(s, NodeKind::Step); }
                if let Some(l) = label { self.b.marks.push((l, from)); if !takes && let Some(Frame::Leave { breaks, .. }) = self.b.frames.pop() { self.b.ends.extend(breaks); } }
                NONE
            }
            Form::Function { .. } => self.function_value(n),
            Form::Later { name, value } => {
                if let Some(k) = self.part(n, name).filter(|k| self.form(*k) != Form::Constant) { self.eval(k); }
                match self.part(n, value) { Some(v) => { self.function(v, Form::Later { name, value }); NONE } None => NONE }
            }
            Form::Class { name, body, private } => self.class(n, name, body, private),
            Form::Unknown => self.unknown(n, Why::Unfamiliar),
        }
    }
    /// Run in order. The value is that of the last one, if the language has it so.
    pub(super) fn steps(&mut self, list: &[Syn]) -> u32 {
        let mut v = NONE;
        for k in list { v = self.run(*k); }
        let last = list.last().is_some_and(|k| self.w.flow.tail && !self.text(*k).ends_with(';'));
        if let Some(k) = list.last() && last && self.form(*k) == Form::Constant { let s = self.span(*k); self.settle(s, NodeKind::Step); }
        if last { v } else { NONE }
    }
    pub(super) fn either(&mut self, n: Syn, of: impl Iterator<Item = u32>) -> u32 {
        let of: Vec<u32> = of.filter(|v| *v != NONE).collect();
        if of.is_empty() { return NONE; }
        let p = self.put(n);
        for v in of { self.same(v, p); }
        p
    }
    pub(super) fn leave(&mut self, j: Jump, values: Given) { let ends = std::mem::take(&mut self.b.ends); self.jump(j, ends, values); }
    /// How this language binds names in statements: Python's are known already.
    pub(super) fn usual(&self) -> Mode { if self.w.flow.assigned { Mode::Set } else { Mode::New } }

    pub(super) fn name_read(&mut self, n: Syn) -> u32 { let s = self.span(n); self.read_at(self.text(n), s) }
    pub(super) fn read_at(&mut self, name: &'a str, at: Span) -> u32 {
        let p = self.place(at);
        let var = self.resolve(name);
        if self.vars[var as usize].kind == Kind::Outside { self.outside.push(p); }
        self.b.waiting.push((var, p, How::Same, 0));
        self.b.seen.push((var, p));
        p
    }
    pub(super) fn operate(&mut self, n: Syn) -> u32 {
        let op = self.operator(n);
        let k = self.live(n);
        if !op.is_empty() && op == self.w.flow.remove { for k in &k { self.prepare(*k); } let s = self.span(n); self.node(s, NodeKind::Step); for k in k { self.bind(k, NONE, How::Same, 0, true, Mode::Set); } return self.put(n); }
        if let [k] = k[..] && !op.is_empty() && (op == self.w.flow.address || op == self.w.flow.pointer) {
            let v = self.eval(k);
            if op == self.w.flow.address { self.point(k); }
            let p = self.put(n);
            self.same(v, p);
            return p;
        }
        let values: Vec<u32> = k.into_iter().map(|k| self.eval(k)).collect();
        let p = self.put(n);
        let how = self.what(op);
        for v in values { self.link(v, p, how, 0, true); }
        p
    }
    /// What the value of an operator has of its sides.
    fn what(&self, op: &str) -> How { if op == self.w.flow.not || self.w.flow.asks.contains(&op) { How::Asked } else { How::Operator } }
    /// A pointer to a variable exists, so it can change without being named.
    pub(super) fn point(&mut self, n: Syn) { if let Some((var, path)) = self.root(n) && path.is_empty() { self.vars[var as usize].pointed = true; } }
    pub(super) fn binary(&mut self, n: Syn, left: Part, right: Part) -> u32 {
        // `a + b + c + …` nests to the left, as deep as it is long.
        let mut spine = vec![n];
        let mut at = n;
        loop {
            if self.w.short.contains(&self.operator(at)) { break; }
            match self.part(at, left) { Some(l) if matches!(self.form(l), Form::Binary { .. }) => { spine.push(l); at = l; } _ => break }
        }
        let mut v = NONE;
        if self.w.short.contains(&self.operator(at)) {
            spine.pop();
            let (yes, no, l) = match self.part(at, left) { Some(l) => self.test(l), None => (vec![], vec![], NONE) };
            let op = self.operator(at);
            let (go, stop) = if op == self.w.flow.and { (yes, no) } else if op == self.w.flow.or { (no, yes) } else { let all = [yes, no].concat(); (all.clone(), all) };
            self.b.ends = go;
            let r = self.part(at, right).map_or(NONE, |r| self.run(r));
            self.b.ends.extend(stop);
            v = self.either(at, [l, r].into_iter());
        }
        for x in spine.into_iter().rev() {
            if self.can_fail(x) { self.b.fails = true; }
            let l = match self.part(x, left) { Some(l) if v == NONE => self.eval(l), _ => v };
            let r = self.part(x, right).map_or(NONE, |r| self.eval(r));
            v = self.put(x);
            let how = self.what(self.operator(x));
            self.link(l, v, how, 0, true);
            self.link(r, v, how, 0, true);
        }
        v
    }
    /// Which name a condition is about, and what must be so for it to hold.
    fn question(&mut self, n: Syn) -> Option<Asked> {
        let n = self.core(n);
        if let Some((var, path)) = self.kept(n) { return Some(Asked { var, path, is: vec![], holds: true, other: false }); }
        if let Form::Call { callee, arguments } = self.form(n) {
            let callee = self.core(self.part(n, callee)?);
            let Form::Member { object, name } = self.form(callee) else { return None };
            let (object, name) = (self.part(callee, object)?, self.text(self.part(callee, name)?));
            let (_, own) = *self.w.flow.checks.iter().find(|c| c.0 == name)?;
            let given = self.live(self.part(n, arguments)?);
            // `x.isdigit()` asks about `x`, `list.includes(x)` too.
            let (x, of) = match given.iter().find_map(|k| self.kept(*k)) { Some(x) => (x, (given.len() == 1).then_some(object)), None if own => (self.kept(object)?, None), None => return None };
            let is = of.and_then(|o| self.constants(o)).unwrap_or_default();
            return Some(Asked { var: x.0, path: x.1, other: is.is_empty(), is, holds: true });
        }
        let op = self.operator(n);
        let holds = match op { "==" | "===" | "is" | "in" => true, "!=" | "!==" | "is not" | "not in" => false, _ => return None };
        let [a, b] = self.live(n)[..] else { return None };
        if op.ends_with("in") {
            let (var, path) = self.kept(a)?;
            let is = self.constants(b).unwrap_or_default();
            return Some(Asked { var, path, other: is.is_empty(), is, holds });
        }
        let (x, c) = match self.kept(a) { Some(v) => (v, b), None => (self.kept(b)?, a) };
        Some(Asked { var: x.0, path: x.1, is: vec![Const::read(self.text(c))?], holds, other: false })
    }
    /// The parts of a list that is written out, if all are constants.
    fn constants(&self, n: Syn) -> Option<Vec<Const>> {
        let n = self.core(n);
        if !matches!(self.form(n), Form::Build { .. }) { return None; }
        self.live(n).into_iter().map(|k| Const::read(self.text(k))).collect()
    }
    /// The same, and the names that lead to something in it: `user.admin`.
    pub(super) fn kept(&mut self, n: Syn) -> Option<(u32, Vec<u32>)> {
        if let Some(v) = self.kept_name(n) { return Some((v, vec![])); }
        let n = self.core(n);
        if !matches!(self.form(n), Form::Member { .. } | Form::Element { .. }) { return None; }
        let (var, path) = self.root(n)?;
        (self.vars[var as usize].owner == self.b.id && !path.iter().any(|n| loose(*n))).then_some((var, path))
    }
    /// The variable of this function that some code names, without more.
    pub(super) fn kept_name(&self, n: Syn) -> Option<u32> {
        let mut n = self.core(n);
        if let Form::Reference { value, .. } = self.form(n) { n = self.core(self.part(n, value)?); }
        if self.form(n) != Form::Name { return None; }
        self.lookup(self.text(n)).filter(|v| self.vars[*v as usize].owner == self.b.id && self.vars[*v as usize].kind == Kind::Variable)
    }
    /// Both ways on from a test, with what holds there.
    pub(super) fn answers(&mut self, ends: Ends, asked: Option<Asked>) -> (Ends, Ends) {
        let (Some(a), [End { certain: true, early: false, .. }]) = (asked, &ends[..]) else { return (ends.clone(), ends) };
        self.b.asked.extend([Asked { holds: !a.holds, ..a.clone() }, a]);
        let n = self.b.asked.len() as u32;
        let with = |fact: u32| ends.iter().map(|e| End { fact, ..*e }).collect();
        (with(n), with(n - 1))
    }
    /// What was only read in a branch, as in `a ? b : c`, belongs there.
    pub(super) fn arm(&mut self, n: Syn) { if !self.b.waiting.is_empty() && !self.b.ends.is_empty() && self.b.ends.iter().all(|e| e.fact != 0) { let s = self.span(self.core(n)); self.node(s, NodeKind::Step); } }
    /// Run a condition: where it goes if it holds, if not, and its value.
    pub(super) fn test(&mut self, n: Syn) -> (Ends, Ends, u32) {
        let form = self.form(n);
        self.depth += 1;
        let out = if self.depth > self.bounds.nesting || n.is_error() { let v = self.eval(n); (self.b.ends.clone(), std::mem::take(&mut self.b.ends), v) } else {
            match form {
                Form::Pass if self.live(n).len() == 1 => {
                    let (t, f, v) = self.test(self.live(n)[0]);
                    let p = self.put(n);
                    self.same(v, p);
                    let node = self.last();
                    self.belong(node);
                    (t, f, p)
                }
                Form::Binary { left, right } if [self.w.flow.and, self.w.flow.or].contains(&self.operator(n)) => {
                    let and = self.operator(n) == self.w.flow.and;
                    let (Some(l), Some(r)) = (self.part(n, left), self.part(n, right)) else { return (vec![], vec![], NONE) };
                    let (t, f, a) = self.test(l);
                    let (go, mut stop) = if and { (t, f) } else { (f, t) };
                    self.b.ends = go;
                    let (t, f, b) = self.test(r);
                    let v = self.either(n, [a, b].into_iter());
                    if and { stop.extend(f); (t, stop, v) } else { stop.extend(t); (stop, f, v) }
                }
                Form::Operate if self.operator(n) == self.w.flow.not && self.live(n).len() == 1 => {
                    let (t, f, v) = self.test(self.live(n)[0]);
                    let p = self.put(n);
                    self.link(v, p, How::Asked, 0, true);
                    let node = self.last();
                    self.belong(node);
                    (f, t, p)
                }
                Form::All => {
                    let (mut no, mut last) = (vec![], NONE);
                    for k in self.live(n) { let (t, f, v) = self.test(k); no.extend(f); self.b.ends = t; last = v; }
                    (std::mem::take(&mut self.b.ends), no, last)
                }
                Form::Matches { target, value } => {
                    let v = self.part(n, value).map_or(NONE, |k| self.eval(k));
                    let s = self.span(n);
                    self.node(s, NodeKind::Test);
                    let no = self.b.ends.clone();
                    if let Some(t) = self.part(n, target) { self.bind(t, v, How::Same, 0, true, Mode::New); }
                    let p = self.put(n);
                    self.link(v, p, How::Asked, 0, true);
                    let node = self.last();
                    self.belong(node);
                    (std::mem::take(&mut self.b.ends), no, p)
                }
                _ => {
                    let v = self.eval(n);
                    let s = self.span(n);
                    // The pieces of a value that ran in several ways meet here.
                    self.settle(s, NodeKind::Test);
                    let e = std::mem::take(&mut self.b.ends);
                    let t = self.text(n);
                    if self.w.flow.always.contains(&t) { (e, vec![], v) } else if self.w.flow.never.contains(&t) { (vec![], e, v) } else { let asked = self.question(n); let (yes, no) = self.answers(e, asked); (yes, no, v) }
                }
            }
        };
        self.depth -= 1;
        out
    }
}
