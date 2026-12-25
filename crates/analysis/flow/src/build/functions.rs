//! Functions, classes, and what happens when a function ends.

use super::*;

impl<'a> Build<'a> {
    // ---- Functions and classes ----
    /// `@a def f` is `f = a(f)`.
    pub(super) fn decorated(&mut self, n: Syn) {
        let is = self.w.flow.decorated.map_or("", |d| d.1);
        let (by, of): (Vec<Syn>, Vec<Syn>) = self.live(n).into_iter().partition(|k| k.kind() == is);
        let with: Vec<(Syn, u32)> = by.into_iter().map(|k| (k, self.eval(k))).collect();
        self.steps(&of);
        let [d] = of[..] else { return };
        let Form::Function { name, .. } = self.form(d) else { return };
        let Some(t) = self.part(d, name) else { return };
        if let Some(f) = self.done.get(&self.span(d)) { self.functions[*f as usize].wrapped = true; }
        let mut v = self.eval(t);
        for (k, a) in with.into_iter().rev() {
            let Some(callee) = self.live(k).first().map(|c| self.span(*c)) else { continue };
            let call = self.span(k);
            let one = |value| Input { value, root: None, parts: vec![] };
            let c = Called { span: call, callee, name: "", function: a, inputs: vec![one(v)], inner: vec![], arguments: vec![Argument { call, callee, position: Position::At(0), place: v }] };
            self.node(call, NodeKind::Call);
            v = self.finish(&c);
        }
        self.bind(t, v, How::Same, 0, false, Mode::Set);
    }
    pub(super) fn function_value(&mut self, n: Syn) -> u32 {
        let form = self.form(n);
        let Form::Function { name, named, .. } = form else { return NONE };
        let p = self.put(n);
        let f = self.function(n, form);
        self.literals.insert(p, f);
        // Whoever has a function made here can call it and get what it gives.
        if self.b.id != 0 || !matches!(named, Named::Block | Named::Here) {
            let f = &self.functions[f as usize];
            let out: Given = f.results.iter().chain(&f.thrown).copied().collect();
            for (r, _) in out { self.link(r, p, How::Return, 0, false); }
        }
        let Some(t) = self.part(n, name) else { return p };
        let s = self.span(t);
        match named {
            Named::Block => if let Some(var) = self.declared.get(&s).copied() {
                let q = self.place(s);
                self.same(p, q);
                self.v.places[q as usize].node = ENTRY;
                self.b.sets[ENTRY as usize].push(Set { var, place: q });
                self.vars[var as usize].sets.push((self.b.id, q, true));
            },
            Named::Here => { let head = Span { start: self.span(n).start, end: s.end }; self.node(head, NodeKind::Step); self.bind(t, p, How::Same, 0, true, Mode::Set); }
            Named::Inside | Named::Nowhere => {}
        }
        p
    }
    /// Read a function apart from the code around it. The code of a `finally`
    /// is read more than once, its functions only the first time.
    pub(super) fn function(&mut self, n: Syn, form: Form) -> u32 {
        let s = self.span(n);
        if let Some(f) = self.done.get(&s) { return *f; }
        let id = self.functions.len() as u32;
        let (code, title) = match form { Form::Function { body, name, .. } => (self.part(n, body), self.part(n, name).map(|k| self.span(k))), _ => (Some(n), None) };
        self.functions.push(Function { span: s, name: title, parent: self.b.id, nodes: 0..0, parameters: vec![], this: NONE, left: vec![], copies: vec![], results: vec![], thrown: vec![], wrapped: false, facts: vec![] });
        self.nodes.push(vec![]);
        self.next.push(vec![]);
        self.asked.push(vec![]);
        self.done.insert(s, id);
        let head = Span { start: s.start, end: code.map_or(s.end, |c| self.span(c).start) };
        let head = Span { end: head.start + self.src.get(head.start as usize..head.end as usize).map_or("", str::trim_end).len() as u32, ..head };
        let outer = std::mem::replace(&mut self.b, body(id, head, s.end));
        self.open();
        if let Form::Function { receiver, lone, parameters, results, own, named, name, .. } = form {
            if let (Named::Inside, Some(t)) = (named, self.part(n, name)) {
                let at = self.span(t);
                let var = self.declare(self.text(t), at, Kind::Fixed);
                let q = self.place(at);
                self.set(var, q, at, true);
            }
            let mut every = vec![];
            if own {
                for (name, holds) in self.w.flow.own {
                    let var = self.variable(Kind::Variable, id);
                    if let Some(s) = self.scopes.last_mut() { s.names.insert(name, var); }
                    let p = self.joint();
                    self.set(var, p, head, true);
                    if *holds { every.push(p); } else { self.b.parameters.push(Parameter { position: Position::Receiver, place: p, default: None }); self.b.given.push((p, var)); }
                }
            }
            if let Some(b) = code { self.whole(b); }
            if let Some(r) = self.part(n, receiver) { for k in self.live(r) { self.parameter(k, &mut 0, true); } }
            let mut at = 0;
            if let Some(k) = self.part(n, lone) { self.parameter(k, &mut at, false); }
            if let Some(l) = self.part(n, parameters) { for k in self.live(l) { self.parameter(k, &mut at, false); } }
            for k in self.part(n, results).map_or(vec![], |r| self.live(r)) {
                let Form::Parameter { target, .. } = self.form(k) else { continue };
                for t in self.parts(k, target) {
                    let s = self.span(t);
                    let p = self.place(s);
                    self.set_name(t, p, Mode::New);
                    if let Some(var) = self.declared.get(&s) { self.b.gives.push((*var, s)); }
                }
            }
            for e in every { let given: Vec<u32> = self.b.parameters.iter().filter(|p| p.position != Position::Receiver).map(|p| p.place).collect(); for g in given { let any = self.path(&[ANY]); self.link(g, e, How::Write, any, false); } }
        }
        if let Some(c) = code {
            let v = self.run(c);
            if v != NONE && !self.b.ends.is_empty() && (self.w.flow.tail || self.form(c) != Form::Block && self.form(c) != Form::Group) { self.b.results.push((v, true)); }
        }
        self.wind_up();
        self.close();
        let done = std::mem::replace(&mut self.b, outer);
        self.end(done);
        id
    }
    pub(super) fn parameter(&mut self, k: Syn, at: &mut u32, receiver: bool) {
        let (targets, value, receiver, many) = match self.form(k) {
            Form::Parameter { target, value, receiver: r, many } => (self.parts(k, target), self.part(k, value), receiver || r, many),
            Form::Default { target, value } => (self.parts(k, target), self.part(k, value), receiver, false),
            Form::Spread if self.live(k).is_empty() => { self.b.named = true; return; }
            _ => (vec![k], None, receiver, false),
        };
        if targets.is_empty() { *at += 1; }
        for t in targets {
            let s = self.span(t);
            let receiver = receiver || *at == 0 && self.b.parameters.is_empty() && self.w.flow.this.contains(&self.text(t));
            let rest = many || self.form(self.core(t)) == Form::Spread;
            let position = if receiver { Position::Receiver } else if self.b.named && !rest { Position::Named(self.text(t).into()) } else if self.w.flow.names_left.is_some_and(|k| self.core(t).kind() == k) { Position::NamesLeft } else if rest { Position::Rest } else { Position::At(*at) };
            if !receiver { *at += 1; }
            self.b.named |= rest;
            let p = self.place(s);
            if !self.w.flow.shares.is_empty() && k.child_by_field_name("type").is_some_and(|t| !self.w.flow.shares.contains(&t.kind())) { self.b.copies.push(p); }
            self.b.parameters.push(Parameter { position, place: p, default: value.map(|v| self.span(v)) });
            match self.form(t) {
                Form::Name => { self.v.places[p as usize].node = ENTRY; self.set_name(t, p, Mode::New); if let Some(var) = self.lookup(self.text(t)) { self.b.given.push((p, var)); } }
                Form::Spread => for t in self.live(t) { self.bind(t, p, How::Same, 0, true, Mode::New); },
                _ => self.bind(t, p, How::Same, 0, true, Mode::New),
            }
            if let Some(v) = value { let s = self.span(k); self.fallback(t, v, s, Mode::New); }
        }
    }
    pub(super) fn class(&mut self, n: Syn, name: Part, body: Part, private: bool) -> u32 {
        let t = self.part(n, name);
        let inner = self.part(n, body);
        let p = self.put(n);
        self.open();
        let mut var = None;
        if let Some(t) = t { let s = self.span(t); var = match self.declared.get(&s) { Some(v) => Some(*v), None => Some(self.declare(self.text(t), s, Kind::Fixed)) }; }
        for k in self.live(n) { if Some(k.id()) != inner.map(|b| b.id()) && Some(k.id()) != t.map(|t| t.id()) { self.run(k); } }
        if let Some(b) = inner {
            if private { if let Some(s) = self.scopes.last_mut() { s.private = true; } self.whole(b); }
            self.hoist(b);
            self.run(b);
        }
        self.close();
        if let (Some(t), Some(var)) = (t, var) {
            let at = self.span(t);
            let head = Span { start: self.span(n).start, end: at.end };
            self.node(head, NodeKind::Step);
            let q = self.place(at);
            self.same(p, q);
            self.set(var, q, at, true);
        }
        p
    }

    // ---- The end of a function ----
    pub(super) fn wind_up(&mut self) {
        self.leave(Jump::Return, vec![]);
        self.b.ends.clear();
        for (ends, label) in std::mem::take(&mut self.b.gotos) {
            match self.b.marks.iter().find(|m| m.0 == label).map(|m| m.1) { Some(to) => self.connect(ends, to), None => { let s = self.b.nodes[0].0; self.gap(Why::Syntax, s) } }
        }
        if !self.b.defers.is_empty() { self.deferred(); }
        for (place, var) in std::mem::take(&mut self.b.given) {
            let to = self.joint();
            self.b.reads.push(Read { var, node: EXIT, before: 0, to, how: How::Same, path: 0 });
            self.b.left.push((place, to));
        }
        // What is in the named results at the very end.
        for (var, at) in std::mem::take(&mut self.b.gives) {
            let p = self.place(at);
            self.b.reads.push(Read { var, node: EXIT, before: 0, to: p, how: How::Same, path: 0 });
            (self.v.places[p as usize].node, self.v.late[p as usize]) = (EXIT, true);
            self.b.results.push((p, true));
        }
    }
    /// Every way out of the function goes through the calls it has put off,
    /// the last one first.
    pub(super) fn deferred(&mut self) {
        let mut defers = std::mem::take(&mut self.b.defers);
        let n = self.b.nodes.len();
        let pairs: Vec<(u32, u32)> = self.b.edges.iter().map(|e| (e.from, e.to)).collect();
        let g = Graph::new(n, &pairs);
        let live = g.reach(ENTRY, NONE);
        let never = defers.extract_if(.., |d| !live[d.0 as usize]).collect::<Vec<_>>();
        let ways: Vec<(Vec<bool>, Vec<bool>)> = defers.iter().map(|d| (g.reach(d.0, NONE), g.reach(ENTRY, d.0))).collect();
        let (out, stay): (Vec<Edge>, Vec<Edge>) = std::mem::take(&mut self.b.edges).into_iter().partition(|e| e.to == EXIT || e.to == FAILED);
        self.b.edges = stay;
        let mut known = Known::default();
        let mut ran = vec![false; defers.len()];
        for e in out {
            // Which calls were put off by now, surely or perhaps?
            let list: Vec<(usize, bool)> = (0..defers.len()).rev().filter(|d| ways[*d].0[e.from as usize] || defers[*d].0 == e.from).map(|d| (d, !ways[d].1[e.from as usize] && e.from != ENTRY)).collect();
            for (d, _) in &list { ran[*d] = true; }
            for (to, certain) in self.unwind(&defers, &ways, &list, 0, e.to, &mut known) { self.b.edges.push(Edge { to, certain: certain && e.certain, ..e }); }
        }
        // The rest exists, but nothing leads to it.
        for (d, r) in defers.iter().zip(ran) { if !r { self.put_off(&d.1); } }
        for d in never { self.put_off(&d.1); }
    }
    /// The calls of `list` from `at` on, and then `to`. Returns where that
    /// can begin.
    pub(super) fn unwind(&mut self, defers: &[(u32, Called<'a>)], ways: &[(Vec<bool>, Vec<bool>)], list: &[(usize, bool)], at: usize, to: u32, known: &mut Known) -> Vec<(u32, bool)> {
        let Some((d, must)) = list.get(at).copied() else { return vec![(to, true)] };
        // On a loop, those before it in the list may have been put off in an
        // earlier round, and so run after it.
        let again: Vec<usize> = (0..=at).filter(|i| ways[d].0[defers[list[*i].0].0 as usize] && ways[list[*i].0].0[defers[d].0 as usize]).collect();
        let from = again.first().copied().unwrap_or(at);
        let key = (list[from..].to_vec(), at - from, to);
        let node = match known.get(&key) { Some(n) => *n, None => {
            let call = &defers[d].1;
            let node = self.put_off(call);
            known.insert(key, node);
            let push = |b: &mut Self, v: Vec<(u32, bool)>, sure: bool, early: bool| for (to, certain) in v { b.b.edges.push(Edge { from: node, to, certain: certain && sure, early, fact: 0 }); };
            let on = self.unwind(defers, ways, list, at + 1, to, known);
            push(self, on, true, false);
            if to != FAILED { let v = self.unwind(defers, ways, list, at + 1, FAILED, known); push(self, v, false, true); }
            // Only a function that is itself put off can end the error.
            let ends_it = match self.literals.get(&call.function) { Some(f) => self.recovering.contains(f), None => !self.w.flow.recover.is_empty() };
            if to == FAILED && ends_it { let v = self.unwind(defers, ways, list, at + 1, EXIT, known); push(self, v, false, true); }
            for i in again {
                let v = self.unwind(defers, ways, list, i, to, known);
                push(self, v, false, false);
                if to != FAILED { let v = self.unwind(defers, ways, list, i, FAILED, known); push(self, v, false, true); }
                if to == FAILED && ends_it { let v = self.unwind(defers, ways, list, i, EXIT, known); push(self, v, false, true); }
            }
            node
        } };
        let mut out = vec![(node, must)];
        if !must { out.extend(self.unwind(defers, ways, list, at + 1, to, known).into_iter().map(|(n, _)| (n, false))); }
        out
    }
    /// The node of a call that was put off.
    pub(super) fn put_off(&mut self, call: &Called<'a>) -> u32 {
        self.b.ends.clear();
        let node = self.node(call.span, NodeKind::Call);
        self.finish(call);
        self.b.ends.clear();
        node
    }
    pub(super) fn end(&mut self, mut b: Body<'a>) {
        if b.recovers { self.recovering.insert(b.id); }
        for (var, to, how, path) in std::mem::take(&mut b.waiting) { b.reads.push(Read { var, node: EXIT, before: 0, to, how, path }); }
        b.edges.sort_unstable_by_key(|e| (e.from, e.to, e.early, !e.certain));
        // Where a test goes on alike either way, nothing holds.
        b.edges.dedup_by(|x, kept| { let same = (x.from, x.to, x.early) == (kept.from, kept.to, kept.early); if same && x.fact != kept.fact { kept.fact = 0; } same });
        let vars = &self.vars;
        let start = &mut self.start;
        let id = b.id;
        // A variable of another function has some value from there.
        let mut enter = |var: u32, v: &mut Values| if vars[var as usize].owner == id { NONE } else { *start.entry(var).or_insert_with(|| v.add(HIDDEN, NONE, 0)) };
        let mut s = Solver::new(id, &b.sets, &b.edges, &mut enter);
        for r in &b.reads {
            let a = self.v.links.len() as u32;
            s.read(r, &mut self.v);
            self.uses.push(Use { var: r.var, function: id, to: r.to, first: a, end: self.v.links.len() as u32 });
        }
        let f = &mut self.functions[id as usize];
        (f.parameters, f.results, f.thrown, f.left, f.copies) = (b.parameters, b.results, b.thrown, b.left, b.copies);
        f.thrown.sort_unstable_by_key(|t| (t.0, !t.1));
        f.thrown.dedup_by_key(|t| t.0);
        self.nodes[id as usize] = b.nodes.iter().map(|(span, kind)| Node { span: *span, kind: *kind, function: id }).collect();
        self.next[id as usize] = b.edges;
        self.asked[id as usize] = b.asked;
    }
}
