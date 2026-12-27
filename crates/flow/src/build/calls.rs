//! Objects, calls, and code that can only be guessed at.

use super::*;

impl<'a> Build<'a> {
    /// The variable an object hangs on, and the names that lead to it.
    pub(super) fn root(&mut self, n: Syn) -> Option<(u32, Vec<u32>)> {
        match self.form(n) {
            Form::Name => { let v = self.resolve(self.text(n)); (self.vars[v as usize].kind == Kind::Variable).then_some((v, vec![])) }
            Form::Member { object, name } => { let mut r = self.root(self.part(n, object)?)?; let k = self.part(n, name)?; let k = self.name(self.text(k)); r.1.push(k); Some(r) }
            Form::Element { object, index } => { let mut r = self.root(self.part(n, object)?)?; let k = self.index(self.part(n, index)); r.1.push(k); Some(r) }
            Form::Pass | Form::Reference { .. } | Form::Spread => { let k = self.live(n); if let [k] = k[..] { self.root(k) } else { None } }
            Form::Slice => { let k = self.live(n); self.root(*k.first()?).map(|r| (r.0, vec![])) }
            Form::Operate => { let op = self.operator(n); if op.is_empty() || op != self.w.flow.pointer && op != self.w.flow.address { return None; } let k = self.live(n); if let [k] = k[..] { self.root(k) } else { None } }
            _ => None,
        }
    }
    /// Objects of variables that code builds something with: in `{a, b: [c]}`
    /// `a` under `a` and `c` under `b`, `0`.
    fn built(&mut self, n: Syn, at: &mut Vec<u32>, out: &mut Vec<(Vec<u32>, (u32, Vec<u32>))>) {
        if out.len() >= self.bounds.parts { return; }
        match self.form(n) {
            Form::Typed { name, body } => { let t = self.part(n, name).map(|k| k.id()); let k = self.part(n, body).or_else(|| self.live(n).into_iter().find(|k| Some(k.id()) != t)); if let Some(k) = k { self.built(k, at, out); } }
            Form::Pass | Form::Reference { .. } => if let [k] = self.live(n)[..] { self.built(k, at, out); },
            Form::Operate if !self.w.flow.address.is_empty() && self.operator(n) == self.w.flow.address => if let [k] = self.live(n)[..] { self.built(k, at, out); },
            Form::Build { list } if at.len() < self.bounds.part_depth => {
                let of = self.positions(n);
                for (i, k) in of {
                    let (name, k) = match self.form(k) {
                        Form::Skip | Form::Spread | Form::Constant => continue,
                        Form::Pair { key, value } => match self.part(k, value) { Some(v) => (self.key(self.part(k, key)), v), None => continue },
                        Form::Shorthand => (self.name(self.text(k)), k),
                        _ if list && self.live(n).len() == 1 => { self.built(k, at, out); continue; }
                        _ => (self.number(i), k),
                    };
                    at.push(name);
                    let r = if self.form(k) == Form::Shorthand { let v = self.resolve(self.text(k)); (self.vars[v as usize].kind == Kind::Variable).then_some((v, vec![])) } else { self.root(k) };
                    match r { Some(r) => out.push((at.clone(), r)), None => self.built(k, at, out) }
                    at.pop();
                }
            }
            _ => {}
        }
    }
    /// The name of an element, if the index says it.
    pub(super) fn index(&mut self, n: Option<Syn>) -> u32 {
        let Some(n) = n else { return ANY };
        let t = self.text(n);
        let plain = matches!(self.form(n), Form::Constant | Form::Operate) && self.live(n).iter().all(|k| self.form(*k) == Form::Constant);
        let quoted = t.len() >= 2 && t.starts_with(['"', '\'', '`']) && t.ends_with(['"', '\'', '`']) && !t.contains('\\');
        if plain && (quoted || !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit())) { self.name(t) } else { ANY }
    }
    /// The same, or by the value at a place.
    pub(super) fn index_at(&mut self, n: Option<Syn>, at: u32) -> u32 {
        let k = self.index(n);
        if k == ANY && at < KEY { KEY | at } else { k }
    }
    pub(super) fn chain(&mut self, n: Syn, skipped: &mut Ends) -> u32 {
        self.depth += 1;
        let v = if self.depth > self.bounds.nesting { self.unknown(n, Why::Deep) } else { match self.form(n) {
            Form::Member { object, name } => {
                let Some(o) = self.part(n, object) else { return NONE };
                let v = self.object(o, n, skipped);
                if self.w.fails(n) { self.b.fails = true; }
                let k = self.part(n, name).map_or(ANY, |k| self.name(self.text(k)));
                let (p, path) = (self.put(n), self.path(&[k]));
                self.link(v, p, How::Read, path, true);
                p
            }
            Form::Element { object, index } => {
                let Some(o) = self.part(n, object) else { return NONE };
                let v = self.object(o, n, skipped);
                let i = self.part(n, index);
                let at = i.map_or(NONE, |i| self.eval(i));
                if self.w.fails(n) { self.b.fails = true; }
                let p = self.put(n);
                if i.is_some_and(|i| self.form(i) == Form::Slice) { self.link(v, p, How::Spread, 0, false); return p; }
                let k = self.index_at(i, at);
                let path = self.path(&[k]);
                self.link(v, p, How::Read, path, !loose(k));
                p
            }
            Form::Call { .. } => { let c = self.called(n, skipped); let s = c.span; self.node(s, NodeKind::Call); let p = self.finish(&c); self.fail_or_stop(&c, p); p }
            _ => self.eval(n),
        } };
        self.depth -= 1;
        v
    }
    /// The object of an access, and the way around the rest if it is empty.
    pub(super) fn object(&mut self, o: Syn, of: Syn, skipped: &mut Ends) -> u32 {
        let v = if matches!(self.form(o), Form::Member { .. } | Form::Element { .. } | Form::Call { .. }) { self.chain(o, skipped) } else { self.eval(o) };
        let mut c = of.walk();
        if of.children(&mut c).any(|k| self.w.optional(k)) { let s = self.span(o); self.settle(s, NodeKind::Test); skipped.extend(self.b.ends.iter().copied()); }
        v
    }
    /// Evaluate the parts of a call.
    pub(super) fn called(&mut self, n: Syn, skipped: &mut Ends) -> Called<'a> {
        let span = self.span(n);
        let Form::Call { callee, arguments } = self.form(n) else { return Called { span, callee: span, name: "", function: NONE, inputs: vec![], inner: vec![], arguments: vec![] } };
        let mut c = Called { span, callee: span, name: "", function: NONE, inputs: vec![], inner: vec![], arguments: vec![] };
        if let Some(k) = self.part(n, callee) {
            (c.callee, c.name) = (self.span(k), self.text(k));
            let k0 = self.core(k);
            let v = self.object(k, n, skipped);
            if let Form::Member { object, .. } | Form::Element { object, .. } = self.form(k0) && let Some(o) = self.part(k0, object) {
                let r = self.root(o);
                // The access has just been linked to its object.
                let o = self.v.links.iter().rev().find(|l| l.to == v).map_or(NONE, |l| l.from);
                c.inputs.push(Input { value: o, root: r, parts: vec![] });
                c.arguments.push(Argument { call: span, callee: c.callee, position: Position::Receiver, place: o });
            } else { c.function = v; }
        }
        let Some(a) = self.part(n, arguments) else { return c };
        let list = if self.form(a) == Form::Arguments { self.live(a) } else { vec![a] };
        let mut spread = false;
        for (i, k) in list.into_iter().enumerate() {
            let (position, k) = match self.form(k) {
                Form::Spread if self.live(k).len() == 1 => { let at = (!spread).then_some(i as u32); spread = true; (Position::Spread(at), k) }
                Form::Spread => { spread = true; (Position::Rest, k) }
                Form::Pair { key, value } => match (self.part(k, key), self.part(k, value)) { (Some(a), Some(v)) => (Position::Named(self.text(a).into()), v), _ => (Position::Rest, k) },
                _ if spread => (Position::Rest, k),
                _ => (Position::At(i as u32), k),
            };
            let r = self.root(k);
            let v = self.eval(k);
            // What is in it keeps its names, so it is the whole that is given.
            let v = if let Position::Spread(_) = position { self.v.links.iter().rev().find(|l| l.to == v).map_or(NONE, |l| l.from) } else { v };
            if v == NONE { continue; }
            if let Some(f) = self.literals.get(&v) { c.inner.push(*f); }
            // It may be a key, as in `m.get("a")`.
            if self.form(k) == Form::Constant { self.index(Some(k)); }
            let mut parts = vec![];
            if r.is_none() { self.built(k, &mut vec![], &mut parts); }
            c.inputs.push(Input { value: v, root: r, parts });
            c.arguments.push(Argument { call: span, callee: c.callee, position, place: v });
        }
        c
    }
    /// The call runs in the node at hand.
    pub(super) fn finish(&mut self, c: &Called<'a>) -> u32 {
        let p = self.place(c.span);
        if c.function != NONE { self.callees.insert(c.function); }
        self.arguments.extend(c.arguments.iter().cloned());
        self.calls.push(Site { call: c.span, callee: c.callee, place: p });
        self.link(c.function, p, How::Call, 0, false);
        for i in &c.inputs { self.link(i.value, p, How::Call, 0, false); }
        for i in &c.inputs {
            let receiver = c.arguments.iter().any(|a| a.position == Position::Receiver && a.place == i.value);
            if let Some((var, path)) = &i.root { let to = self.touch(*var, path, p, c.span); if to != NONE { self.touches.push(Touch { call: p, given: i.value, to, path: path.clone(), exact: true, inside: vec![], receiver }); } }
            for (inside, (var, path)) in &i.parts { let to = self.touch(*var, path, p, c.span); if to != NONE { self.touches.push(Touch { call: p, given: i.value, to, path: path.clone(), exact: true, inside: inside.clone(), receiver }); } }
            if i.value != NONE { self.changes.push(Change { object: i.value, value: p, path: 0, open: true, root: i.root.as_ref().map_or(NONE, |r| r.0) }); }
        }
        // It may call a function it is given, with whatever it has.
        for f in &c.inner { let to: Vec<u32> = self.functions[*f as usize].parameters.iter().map(|p| p.place).collect(); for t in to { self.link(p, t, How::Call, 0, false); } }
        if self.w.flow.evals.contains(&c.name) {
            self.gap(Why::Eval, c.span);
            let all: Vec<u32> = self.scopes.iter().flat_map(|s| s.names.values().copied()).collect();
            self.disturb(all, p, c.span);
        }
        if !self.w.flow.recover.is_empty() && c.name == self.w.flow.recover { self.b.recovers = true; }
        if let [e] = self.b.ends[..] { self.belong(e.node); }
        p
    }
    pub(super) fn fail_or_stop(&mut self, c: &Called<'a>, value: u32) {
        let stop = self.w.flow.stops.iter().find(|s| s.0 == c.name).filter(|s| !c.name.contains('.') && self.lookup(c.name).is_none() || s.0.contains(['.', ':']));
        let ends: Ends = self.b.ends.iter().map(|e| End { certain: stop.is_some(), early: true, ..*e }).collect();
        self.jump(Jump::Fail, ends, vec![(value, stop.is_some())]);
        if let Some((_, sure)) = stop { if *sure { self.b.ends.clear(); } else { for e in &mut self.b.ends { e.certain = false; } } }
    }
    /// Unseen code may read and set these variables.
    pub(super) fn disturb(&mut self, mut vars: Vec<u32>, by: u32, span: Span) {
        vars.sort_unstable();
        vars.dedup();
        for var in vars.iter().copied() {
            if self.vars[var as usize].owner != self.b.id { self.vars[var as usize].shared = true; }
            let read = self.joint();
            self.read_now(var, read, How::Same, 0, span);
            self.link(read, by, How::Call, 0, false);
        }
        for var in vars {
            let j = self.joint();
            self.read_now(var, j, How::Same, 0, span);
            self.v.links.push(Link { from: by, to: j, path: 0, how: How::Call, certain: false });
            self.set(var, j, span, false);
            self.vars[var as usize].pointed = true;
        }
    }
    /// Code that cannot be followed: it may use every name in it, set it, and
    /// go anywhere.
    pub(super) fn unknown(&mut self, n: Syn, why: Why) -> u32 {
        let s = self.span(n);
        self.gap(why, s);
        self.blur(n)
    }
    pub(super) fn blur(&mut self, n: Syn) -> u32 {
        let s = self.span(n);
        let p = self.place(s);
        let vars = self.mentions(n, p);
        self.b.fails = true;
        self.node(s, NodeKind::Step);
        self.disturb(vars, p, s);
        let ends: Ends = self.b.ends.iter().map(|e| End { certain: false, ..*e }).collect();
        self.jump(Jump::Return, ends.clone(), vec![]);
        self.b.results.push((p, false));
        for i in 0..self.b.frames.len() {
            match self.b.frames[i] {
                Frame::Loop { .. } => { self.jump(Jump::Break(i), ends.clone(), vec![]); self.jump(Jump::Continue(i), ends.clone(), vec![]); }
                Frame::Leave { .. } => self.jump(Jump::Break(i), ends.clone(), vec![]),
                _ => {}
            }
        }
        self.b.ends = ends;
        p
    }
    /// Every name in some code, as possible parts of `into`.
    pub(super) fn mentions(&mut self, n: Syn, into: u32) -> Vec<u32> {
        let (mut vars, mut c, mut depth) = (vec![], n.walk(), 0);
        loop {
            let k = c.node();
            if matches!(self.form(k), Form::Name | Form::Shorthand) && k.child_count() == 0 {
                let v = self.name_read(k);
                self.link(v, into, How::Call, 0, false);
                let var = self.resolve(self.text(k));
                if self.vars[var as usize].kind == Kind::Variable { vars.push(var); }
            } else if self.form(k) == Form::Constant { for (name, at) in self.inline(k) { let v = self.read_at(name, at); self.link(v, into, How::Call, 0, false); } }
            if c.goto_first_child() { depth += 1; continue; }
            loop {
                if depth == 0 { return vars; }
                if c.goto_next_sibling() { break; }
                c.goto_parent();
                depth -= 1;
            }
        }
    }
    /// Variables named in the braces of a text: `"{name:>8}"`.
    pub(super) fn inline(&self, n: Syn) -> Vec<(&'a str, Span)> {
        let t = self.text(n);
        if !t.contains('{') || !t.contains('"') || self.w.flow.macros.is_empty() { return vec![]; }
        let (b, mut i, mut out) = (t.as_bytes(), 0, vec![]);
        while i + 1 < b.len() {
            if b[i] != b'{' { i += 1; continue; }
            if b[i + 1] == b'{' { i += 2; continue; }
            // `{x:w$}` names two.
            let end = t[i..].find('}').map_or(b.len(), |e| i + e);
            let mut at = i + 1;
            for (k, part) in t[i + 1..end].split([':', '$', '.', '>', '<', '^', '?', '#', '0']).enumerate() {
                let word = !part.is_empty() && !part.as_bytes()[0].is_ascii_digit() && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || !c.is_ascii());
                if word && (k == 0 || b.get(at + part.len()) == Some(&b'$')) { let s = self.span(n).start + at as u32; out.push((part, Span { start: s, end: s + part.len() as u32 })); }
                at += part.len() + 1;
            }
            i = end;
        }
        out
    }
    pub(super) fn expand(&mut self, n: Syn, name: Part, body: Part) -> u32 {
        let called = self.part(n, name).map_or("", |k| self.text(k));
        let known = self.w.flow.macros.iter().find(|m| m.0 == called.rsplit(':').next().unwrap_or("")).map(|m| m.1);
        let (Some(expands), Some(tokens)) = (known, self.part(n, body)) else { return self.unknown(n, Why::Macro) };
        let s = self.span(n);
        let at = self.span(tokens);
        let code = self.src.get(at.start as usize + 1..(at.end as usize).max(at.start as usize + 2) - 1).unwrap_or("");
        let p = self.place(s);
        let how = if expands == Expands::Text { How::Operator } else { How::Call };
        let read = if code.trim().is_empty() { None } else { Some((self.reparse)(code)) };
        match read {
            None => {}
            Some(Some((_, tree, from))) => {
                let shift = std::mem::replace(&mut self.shift, at.start as i64 + 1 - from as i64);
                let mut k = tree.root_node();
                while !matches!(self.form(k), Form::Arguments) {
                    let mut c = k.walk();
                    let inner = k.named_children(&mut c).find(|x| x.start_byte() <= from && x.end_byte() >= from + code.trim_end().len());
                    match inner { Some(x) => k = x, None => break }
                }
                let list = match self.form(k) { Form::Arguments | Form::Block => self.live(k), _ => vec![k] };
                for (i, k) in list.into_iter().enumerate() {
                    // `name = value` names an argument; it assigns nothing.
                    let k = match self.form(k) { Form::Assign { value, .. } => self.part(k, value).unwrap_or(k), _ => k };
                    for (name, at) in self.inline(k) { let v = self.read_at(name, at); self.link(v, p, how, 0, how == How::Operator); }
                    let v = self.eval(k);
                    if expands == Expands::List { let i = self.number(i); let i = self.path(&[i]); self.link(v, p, How::Write, i, true); } else { self.link(v, p, how, 0, how == How::Operator); }
                }
                self.shift = shift;
            }
            // Patterns and the like: only names are known, and that nothing leaves.
            Some(None) if !code.contains(['?', '=', '|']) && !["return", "break", "continue", "await"].iter().any(|w| code.contains(w)) => { self.mentions(tokens, p); }
            Some(None) => { self.b.fresh.clear(); self.gap(Why::Macro, s); return self.blur(n); }
        }
        self.b.fails = !matches!(expands, Expands::Stop | Expands::Return);
        self.node(s, NodeKind::Call);
        match expands {
            Expands::Stop => self.leave(Jump::Fail, vec![(p, true)]),
            Expands::Return => { self.b.results.push((p, true)); self.leave(Jump::Return, vec![]); }
            Expands::MayReturn => { self.b.results.push((p, true)); let e = self.b.ends.clone(); self.jump(Jump::Return, e, vec![]); }
            _ => {}
        }
        p
    }
    /// Put the parts of `n` into the object at `p`.
    pub(super) fn build(&mut self, n: Syn, p: u32, skip: Option<usize>) {
        if let Form::Pair { .. } = self.form(n) { self.element(n, p, 0); return; }
        let list = self.live(n);
        if let (Form::Build { list: true }, [k]) = (self.form(n), &list[..]) { let v = self.eval(*k); self.same(v, p); return; }
        let mut spread = false;
        let mut named: Vec<usize> = vec![];
        // What comes after `...o`, or stands beside Rust's `..o`, replaces parts of it.
        let (mut given, mut fills): (Vec<u32>, bool) = (vec![], false);
        let mut spreads: Vec<(usize, usize)> = vec![];
        let keyed = self.keyed;
        if self.w.flow.keyed.contains(&n.kind()) { self.keyed = self.keyed.max(1); }
        for (i, k) in self.positions(n) {
            if Some(k.id()) == skip || self.form(k) == Form::Skip { continue; }
            let form = self.form(k);
            let name = matches!(form, Form::Pair { .. } | Form::Shorthand) || matches!(form, Form::Function { name, .. } if self.part(k, name).is_some());
            let first = self.v.links.len();
            spread |= self.form(k) == Form::Spread;
            let i = if spread { ANY } else { self.number(i) };
            let to = self.element(k, p, i);
            // What comes later can replace what was given a name before.
            if name || form == Form::Spread { for i in &named { let l = &mut self.v.links[*i]; if to == ANY || [ANY, to].contains(&self.v.paths[l.path as usize][0]) { l.certain = false; } } }
            if form == Form::Fill { fills = true; }
            if matches!(form, Form::Spread | Form::Fill) { spreads.extend((first..self.v.links.len()).filter(|l| self.v.links[*l].to == p && self.v.links[*l].how == How::Spread).map(|l| (l, given.len()))); }
            if name && !loose(to) { given.push(to); }
            if name { named.extend((first..self.v.links.len()).filter(|l| self.v.links[*l].to == p && self.v.links[*l].how == How::Write)); }
        }
        self.keyed = keyed;
        for (l, from) in spreads {
            let from = if fills { 0 } else { from };
            let mut last = l;
            for name in &given[from..] {
                let (j, path) = (self.joint(), self.path(&[*name]));
                self.v.links[last].to = j;
                last = self.v.links.len();
                self.link(j, p, How::Keep, path, true);
            }
        }
    }
    /// Children with their position, which counts holes: `[a, , b]`.
    pub(super) fn positions<'t>(&self, n: Syn<'t>) -> Vec<(usize, Syn<'t>)> {
        let (mut c, mut i, mut out) = (n.walk(), 0, vec![]);
        for k in n.children(&mut c) { if !k.is_named() { if k.kind() == "," { i += 1; } } else if !k.is_extra() { out.push((i, k)); } }
        out
    }
    /// Returns the name under which it is found, or `ANY`.
    pub(super) fn element(&mut self, k: Syn, p: u32, at: u32) -> u32 {
        let (name, v) = match self.form(k) {
            Form::Pair { key, value } => {
                let name = self.key(self.part(k, key));
                let inner = self.keyed.saturating_sub(1);
                let keyed = std::mem::replace(&mut self.keyed, inner);
                let v = self.part(k, value).map_or(NONE, |v| self.eval(v));
                self.keyed = keyed;
                (name, v)
            }
            Form::Shorthand => (self.name(self.text(k)), self.eval(k)),
            Form::Spread | Form::Fill => { for i in self.live(k) { let v = self.eval(i); self.link(v, p, How::Spread, 0, false); } self.b.fails |= self.can_fail(k); return ANY; }
            Form::Function { name, .. } if self.part(k, name).is_some() => { let v = self.eval(k); (self.key(self.part(k, name)), v) }
            _ => (at, self.eval(k)),
        };
        let path = self.path(&[name]);
        self.link(v, p, How::Write, path, true);
        name
    }
    /// `[k]`: brackets make a key an expression in every way.
    pub(super) fn named_apart(&self, k: Syn) -> bool { self.text(k).starts_with('[') && self.form(self.core(k)) != Form::Constant }
    /// The name a key stands for; evaluates it if it is an expression.
    pub(super) fn key(&mut self, k: Option<Syn>) -> u32 {
        let Some(k) = k else { return ANY };
        let c = self.core(k);
        // `{[k]: 1}`, but also Go's `{k: 1}` where `k` is a variable.
        if c.id() != k.id() && !matches!(self.form(c), Form::Constant | Form::Name) || c.id() != k.id() && self.named_apart(k) || self.form(c) == Form::Name && (self.keyed > 0 || self.lookup(self.text(c)).is_some()) { self.eval(c); return self.index(Some(c)); }
        match self.form(c) { Form::Constant | Form::Name | Form::Skip | Form::Shorthand => { let t = self.text(c); if t.contains('\\') { ANY } else { self.name(t) } } _ => { self.eval(c); self.index(Some(c)) } }
    }
}
