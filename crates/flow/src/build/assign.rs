//! Everything that gives a value to a name or to a part of an object.

use super::*;

impl<'a> Build<'a> {
    /// Evaluate the objects and indexes in a target before the node that
    /// assigns to it.
    pub(super) fn prepare(&mut self, n: Syn) {
        match self.form(n) {
            Form::Member { object, .. } | Form::Element { object, .. } => {
                let Some(o) = self.part(n, object) else { return };
                let object = self.eval(o);
                let name = match self.form(n) {
                    Form::Member { name, .. } => self.part(n, name).map_or(ANY, |k| self.name(self.text(k))),
                    Form::Element { index, .. } => { let i = self.part(n, index); let at = i.map_or(NONE, |i| self.eval(i)); self.index_at(i, at) }
                    _ => ANY,
                };
                if self.w.fails(n) { self.b.fails = true; }
                let root = self.root(o);
                let sets = self.times_set(&root);
                self.ready.insert(n.id(), Target { object, name, root, sets });
            }
            Form::Operate => if let [k] = self.live(n)[..] { let object = self.eval(k); let root = self.root(k); let sets = self.times_set(&root); self.ready.insert(n.id(), Target { object, name: NONE, root, sets }); },
            Form::Name | Form::Constant | Form::Skip | Form::Shorthand => {}
            Form::Pair { value, .. } => if let Some(k) = self.part(n, value) { self.prepare(k); },
            Form::Default { target, .. } => if let Some(k) = self.part(n, target) { self.prepare(k); },
            _ => for k in self.live(n) { self.prepare(k); },
        }
    }
    pub(super) fn times_set(&self, root: &Option<(u32, Vec<u32>)>) -> usize { root.as_ref().map_or(0, |r| self.vars[r.0 as usize].sets.iter().filter(|s| s.2).count()) }
    /// A prepared target. In `o.a = (o = x)` it no longer hangs on `o`.
    pub(super) fn take(&mut self, n: Syn) -> Option<Target> {
        let mut t = self.ready.remove(&n.id())?;
        if self.times_set(&t.root) != t.sets { t.root = None; }
        Some(t)
    }
    /// What a target holds before it is changed, its parts evaluated already.
    pub(super) fn current(&mut self, n: Syn) -> u32 {
        let Some((object, name)) = self.ready.get(&n.id()).map(|t| (t.object, t.name)) else { return self.eval(n) };
        let p = self.put(n);
        if name == NONE { self.same(object, p); } else { let path = self.path(&[name]); self.link(object, p, How::Read, path, !loose(name)); }
        p
    }
    /// Give `n`, a name, a pattern or a part of an object, a value.
    pub(super) fn bind(&mut self, n: Syn, from: u32, how: How, path: u32, certain: bool, mode: Mode) {
        self.depth += 1;
        if self.depth > self.bounds.nesting { self.unknown(n, Why::Deep); self.depth -= 1; return; }
        let s = self.span(n);
        if self.can_fail(n) && matches!(self.form(n), Form::Build { .. }) { let node = self.here(s); self.jump(Jump::Fail, vec![End { node, certain: false, early: true, fact: 0 }], vec![]); }
        match self.form(n) {
            Form::Name | Form::Shorthand | Form::Dotted => {
                let t = self.text(n);
                if t == "_" && self.lookup(t).is_none() || (self.w.flow.constant)(t) || self.form(n) == Form::Dotted && self.kids(n).len() > 1 { self.depth -= 1; return; }
                let p = self.place(s);
                let (from, how, path) = if self.form(n) == Form::Shorthand { let i = self.name(t); (from, How::Read, self.path(&[i])) } else { (from, how, path) };
                self.link(from, p, how, path, certain);
                self.set_name(n, p, mode);
            }
            Form::Member { .. } | Form::Element { .. } => {
                if !self.ready.contains_key(&n.id()) { self.prepare(n); }
                let Some(t) = self.take(n) else { self.depth -= 1; return };
                let p = self.place(s);
                self.link(from, p, how, path, certain);
                self.put_in(if from == NONE { NONE } else { p }, t.object, t.root, t.name, s);
                let node = self.here(s);
                (self.v.places[p as usize].node, self.v.late[p as usize]) = (node, true);
            }
            Form::Operate => {
                let Some(t) = self.take(n) else { self.depth -= 1; return };
                let p = self.place(s);
                self.link(from, p, how, path, certain);
                if let Some((var, path)) = t.root {
                    let (j, path) = (self.joint(), self.path(&path));
                    if path != 0 { self.read_now(var, j, How::Kept, 0, s); }
                    self.link(p, j, How::Write, path, true);
                    self.set(var, j, s, false);
                }
                if t.object != NONE { self.changes.push(Change { object: t.object, value: p, path: 0, open: false, root: NONE }); }
                let node = self.here(s);
                (self.v.places[p as usize].node, self.v.late[p as usize]) = (node, true);
            }
            Form::Pass => for k in self.live(n) { self.bind(k, from, how, path, certain, mode); },
            Form::Build { list: true } if self.live(n).len() == 1 => { let k = self.live(n)[0]; self.bind(k, from, how, path, certain, mode); }
            Form::Build { .. } | Form::Typed { .. } => {
                let skip = if let Form::Typed { name, .. } = self.form(n) { self.part(n, name).map(|k| k.id()) } else { None };
                let p = self.place(s);
                self.link(from, p, how, path, certain);
                let (mut rest, mut i) = (false, 0);
                for (at, k) in self.positions(n) {
                    if Some(k.id()) == skip || self.form(k) == Form::Skip { continue; }
                    // `Some(x)`: the name stands before the first position.
                    i = if skip.is_some() { at } else { at.max(i) };
                    match self.form(k) {
                        Form::Spread => { rest = true; for k in self.live(k) { self.bind(k, p, How::Spread, 0, false, mode); } }
                        Form::Pair { key, value } => {
                            let key = self.part(k, key);
                            match self.part(k, value) {
                                Some(v) => { let name = if key.is_some_and(|k| self.form(k) == Form::Name) { let t = self.text(key.unwrap_or(k)); self.name(t) } else { self.key(key) }; let path = self.path(&[name]); self.bind(v, p, How::Read, path, name != ANY, mode); }
                                None => if let Some(k) = key { self.bind(k, p, How::Read, 0, true, mode); },
                            }
                        }
                        Form::Shorthand => self.bind(k, p, How::Read, 0, true, mode),
                        Form::Default { target, .. } if self.part(k, target).is_some_and(|t| self.form(t) == Form::Shorthand) => self.bind(k, p, How::Read, 0, true, mode),
                        _ => { let name = if rest { ANY } else { self.number(i) }; let path = self.path(&[name]); self.bind(k, p, How::Read, path, name != ANY, mode); }
                    }
                }
            }
            Form::Default { target, value } => {
                let (Some(t), Some(v)) = (self.part(n, target), self.part(n, value)) else { self.depth -= 1; return };
                self.bind(t, from, how, path, certain, mode);
                self.fallback(t, v, s, mode);
            }
            Form::Every => {
                // Each side of `A(x) | B(x)` may be the one that gave `x`.
                let mut names = vec![];
                for (i, k) in self.live(n).into_iter().enumerate() {
                    let mut here = vec![];
                    self.bound(k, &mut here);
                    let again: Vec<u32> = here.iter().filter(|k| names.contains(&self.text(**k))).filter_map(|k| self.lookup(self.text(*k))).collect();
                    for k in &here { if i > 0 && let Some(v) = self.lookup(self.text(*k)).filter(|v| again.contains(v)) { let s = self.span(*k); self.declared.insert(s, v); } }
                    names.extend(here.iter().map(|k| self.text(*k)));
                    let olds: Vec<(u32, u32)> = again.iter().map(|v| { let j = self.joint(); self.read_now(*v, j, How::Same, 0, s); (*v, j) }).collect();
                    self.bind(k, from, how, path, certain, mode);
                    for (v, old) in olds { let j = self.joint(); self.read_now(v, j, How::Same, 0, s); self.same(old, j); self.set(v, j, s, false); }
                }
            }
            Form::Spread => for k in self.live(n) { self.bind(k, from, How::Spread, 0, false, mode); },
            Form::Constant | Form::Skip | Form::Call { .. } | Form::Pair { .. } => {}
            Form::Macro { .. } | Form::Unknown => { self.eval(n); }
            _ => {}
        }
        self.depth -= 1;
        if let [e] = self.b.ends[..] && self.b.waiting.is_empty() { self.belong(e.node); }
    }
    /// The part `name` of an object becomes this value, or goes if it is `NONE`.
    pub(super) fn put_in(&mut self, value: u32, object: u32, root: Option<(u32, Vec<u32>)>, name: u32, span: Span) {
        let through = root.as_ref().map_or(NONE, |r| r.0);
        if let Some((var, mut path)) = root {
            path.push(name);
            let known = !path.iter().any(|n| loose(*n));
            let keeps = path.split_last().is_some_and(|(n, before)| *n != ANY && !before.iter().any(|n| loose(*n)));
            let (j, path) = (self.joint(), self.path(&path));
            self.read_now(var, j, if keeps { How::Keep } else { How::Kept }, if keeps { path } else { 0 }, span);
            self.link(value, j, How::Write, path, known);
            // In `[o, o.a = x]` the first `o` has changed too.
            for i in 0..self.b.seen.len() { let (v, p) = self.b.seen[i]; if v == var && p != object { self.link(value, p, How::Alias, path, false); } }
            if value != NONE { self.stored.push(value); }
            self.set(var, j, span, false);
        }
        let path = self.path(&[name]);
        if object != NONE { self.changes.push(Change { object, value, path, open: false, root: through }); }
    }
    pub(super) fn set_name(&mut self, n: Syn, p: u32, mode: Mode) {
        let s = self.span(n);
        let var = match mode { Mode::New => self.declare(self.text(n), s, Kind::Variable), Mode::Set => self.resolve(self.text(n)) };
        self.set(var, p, s, true);
    }
    /// `target` gets this value instead if it was given none.
    pub(super) fn fallback(&mut self, target: Syn, value: Syn, span: Span, mode: Mode) {
        let given = self.here(span);
        let v = self.eval(value);
        self.node(span, NodeKind::Step);
        self.bind(target, v, How::Same, 0, true, mode);
        self.b.ends.push(End { node: given, certain: true, early: false, fact: 0 });
    }
    /// `v, ok := m[k]`: what is given to `targets` is a pair then, and the value
    /// of `m[k]` is the first of it.
    fn found(&mut self, v: u32, value: Syn, targets: usize) -> u32 {
        let mut k = value;
        if targets != 2 || v == NONE { return v; }
        while !self.w.flow.found.contains(&k.kind()) { match (self.form(k), &self.live(k)[..]) { (Form::Build { list: true } | Form::Pass, [one]) => k = *one, _ => return v } }
        let (j, first) = (self.joint(), self.name("0"));
        let first = self.path(&[first]);
        self.link(v, j, How::Write, first, true);
        j
    }
    pub(super) fn assign(&mut self, n: Syn, target: Part, value: Part) -> u32 {
        let (Some(t), Some(value)) = (self.part(n, target), self.part(n, value)) else { return NONE };
        let s = self.span(n);
        let op = if n.child_by_field_name("operator").is_some() { self.operator(n) } else { "=" };
        let late = op == "=" && self.w.flow.value_first;
        if !late { self.prepare(t); }
        let old = if op == "=" { NONE } else { self.current(t) };
        let short = op.strip_suffix('=').filter(|o| self.w.short.contains(o));
        let mut stop = vec![];
        if short.is_some() { let c = self.span(t); self.settle(c, NodeKind::Test); stop = self.b.ends.clone(); }
        let new = self.eval(value);
        if late { self.prepare(t); }
        let p = self.place(s);
        self.node(s, NodeKind::Step);
        // In `x = (o.a = o)` the object has changed since it was read.
        let kept = if matches!(self.form(t), Form::Name) { How::Same } else { How::Kept };
        self.link(new, p, if op == "=" || short.is_some() { kept } else { How::Operator }, 0, true);
        self.link(old, p, if short.is_some() { How::Same } else { How::Operator }, 0, true);
        let from = if op == "=" || short.is_some() { let many = if let Form::Build { list: true } = self.form(t) { self.positions(t).len() } else { 1 }; self.found(new, value, many) } else { p };
        self.bind(t, from, How::Same, 0, true, Mode::Set);
        if self.form(t) == Form::Name { let var = self.resolve(self.text(t)); self.b.seen.push((var, p)); }
        self.b.ends.extend(stop);
        p
    }
    pub(super) fn declaration(&mut self, n: Syn, target: Part, value: Part, otherwise: Part) {
        let targets = self.parts(n, target);
        let v = self.part(n, value).map_or(NONE, |k| {
            let v = self.eval(k);
            let many = match &targets[..] { [t] if self.form(*t) == (Form::Build { list: true }) => self.positions(*t).len(), t => t.len() };
            self.found(v, k, many)
        });
        let s = self.span(n);
        let other = self.part(n, otherwise);
        self.node(s, if other.is_some() { NodeKind::Test } else { NodeKind::Step });
        if let Some(o) = other { let yes = self.b.ends.clone(); self.run(o); let left = std::mem::replace(&mut self.b.ends, yes); self.b.ends.extend(left); }
        // Go's `a, err := f()` sets an `a` that the block already has.
        let again = self.word(n, &[":="]);
        for (i, t) in targets.iter().enumerate() {
            if again { self.known(*t); }
            if targets.len() > 1 { let i = self.number(i); let i = self.path(&[i]); self.bind(*t, v, How::Read, i, true, Mode::New); } else { self.bind(*t, v, How::Same, 0, true, Mode::New); }
        }
    }
    pub(super) fn known(&mut self, pattern: Syn) {
        let mut names = vec![];
        self.bound(pattern, &mut names);
        for k in names { let s = self.span(k); if let Some(v) = self.scopes.last().and_then(|x| x.names.get(self.text(k)).copied()) { self.declared.insert(s, v); } }
    }
}
