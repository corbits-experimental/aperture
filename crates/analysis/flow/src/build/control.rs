//! Loops, choices and errors.

use super::*;

impl<'a> Build<'a> {
    // ---- Loops and choices ----
    #[allow(clippy::too_many_arguments)]
    pub(super) fn repeat(&mut self, n: Syn, mut init: Part, mut test: Part, mut step: Part, body: Part, otherwise: Part, body_first: bool) -> u32 {
        let inner = self.part(n, body);
        let mut head = n;
        if let Some(h) = self.part(n, test).filter(|h| Some(h.id()) != inner.map(|b| b.id())) {
            match self.form(h) {
                Form::Loop { init: i, test: t, step: s, .. } => { (init, test, step, head) = (i, t, s, h); }
                Form::Each { .. } => return self.each(n, h, body, otherwise),
                _ => {}
            }
        } else { test = Part::Missing; }
        let labels = self.labels(n);
        self.open();
        if let Some(i) = self.part(head, init) { self.run(i); }
        let test = self.part(head, test).filter(|t| self.form(*t) != Form::Skip);
        let from = self.count();
        let mut no = vec![];
        self.open();
        if !body_first && let Some(t) = test { let (y, f, _) = self.test(t); self.b.ends = y; no = f; }
        self.b.frames.push(Frame::Loop { labels, breaks: vec![], continues: vec![], values: vec![] });
        if let Some(b) = inner { self.run(b); }
        let Some(Frame::Loop { breaks, continues, values, .. }) = self.b.frames.pop() else { return NONE };
        self.b.ends.extend(continues);
        self.close();
        if let Some(t) = self.part(head, step) { self.run(t); }
        if body_first && let Some(t) = test { let (y, f, _) = self.test(t); self.b.ends = y; no = f; }
        if self.count() == from { let s = self.span(n); self.node(s, NodeKind::Step); }
        let round = std::mem::replace(&mut self.b.ends, no);
        self.connect(round, from);
        self.close();
        for k in self.parts(n, otherwise) { self.run(k); }
        self.b.ends.extend(breaks);
        self.either(n, values.into_iter().map(|v| v.0))
    }
    pub(super) fn labels(&mut self, n: Syn) -> Vec<&'a str> { let mut l = std::mem::take(&mut self.b.labels); l.extend(self.label(n)); l }
    /// The node that takes the next element, and where its parts are.
    pub(super) fn next_element(&mut self, h: Syn) -> u32 {
        let Form::Each { target, source, keys, fresh, .. } = self.form(h) else { return NONE };
        let (t, src) = (self.part(h, target), self.part(h, source));
        if let Some(t) = t { self.prepare(t); }
        let v = src.map_or(NONE, |k| self.eval(k));
        if self.w.fails(h) { self.b.fails = true; }
        // The source runs once, the head for each element.
        if let Some(k) = src && !self.b.waiting.is_empty() { let s = self.span(k); let fails = std::mem::take(&mut self.b.fails); self.settle(s, NodeKind::Step); self.b.fails = fails; }
        let whole = self.span(h);
        let s = match (t, src) { (Some(t), Some(k)) => { let (a, b) = (self.span(t), self.span(k)); Span { start: a.start.min(b.start), end: a.end.max(b.end) } } _ => whole };
        let node = self.node(s, NodeKind::Test);
        let how = if !keys.is_empty() && self.word(h, &[keys]) { How::Operator } else { How::Each };
        // The names in an object are no part of what is under them.
        let keys = |b: &mut Self| { let (j, k) = (b.joint(), b.name("\0key")); let k = b.path(&[k]); b.link(v, j, How::Read, k, true); j };
        let mode = match fresh { Fresh::Always => Mode::New, Fresh::Never => Mode::Set, Fresh::Word(w) => if self.word(h, w) { Mode::New } else { Mode::Set } };
        if let Some(t) = t {
            // Go's `for i, x := range xs`: the second is the element.
            if let (Form::Build { list: true }, k) = (self.form(t), self.live(t)) { for (i, k) in k.iter().enumerate() { let from = if i == 1 { v } else { keys(self) }; self.bind(*k, from, if i == 1 { How::Each } else { How::Operator }, 0, true, mode); } }
            // The value of a map's element is the second of two, that of a list
            // is what is in it.
            else if self.w.flow.pairs && how == How::Each && matches!(self.form(t), Form::Build { .. }) && self.positions(t).last().is_some_and(|l| l.0 == 1) {
                let (value, pair, one) = (self.joint(), self.joint(), self.name("1"));
                let one = self.path(&[one]);
                self.link(v, value, How::Each, 0, false);
                self.link(value, pair, How::Write, one, true);
                self.link(v, pair, How::Each, 0, true);
                self.bind(t, pair, How::Same, 0, true, mode);
            } else { let from = if how == How::Operator { keys(self) } else { v }; self.bind(t, from, how, 0, true, mode); }
        }
        node
    }
    pub(super) fn each(&mut self, n: Syn, h: Syn, body: Part, otherwise: Part) -> u32 {
        let labels = self.labels(n);
        self.open();
        let node = self.next_element(h);
        self.b.frames.push(Frame::Loop { labels, breaks: vec![], continues: vec![], values: vec![] });
        if let Some(b) = self.part(n, body) { self.run(b); }
        let Some(Frame::Loop { breaks, continues, .. }) = self.b.frames.pop() else { return NONE };
        let mut round = std::mem::replace(&mut self.b.ends, vec![End { node, certain: true, early: false, fact: 0 }]);
        round.extend(continues);
        self.connect(round, node);
        self.close();
        for k in self.parts(n, otherwise) { self.run(k); }
        self.b.ends.extend(breaks);
        NONE
    }
    pub(super) fn comprehension(&mut self, n: Syn, body: Part) -> u32 {
        let what = self.part(n, body);
        let p = self.put(n);
        self.open();
        let mut heads: Vec<u32> = vec![];
        for k in self.live(n) {
            if Some(k.id()) == what.map(|w| w.id()) { continue; }
            match self.form(k) {
                Form::Each { .. } => {
                    let h = self.next_element(k);
                    if let Some(up) = heads.last() { self.connect(vec![End { node: h, certain: true, early: false, fact: 0 }], *up); }
                    heads.push(h);
                }
                Form::ElseIf { test, .. } => if let Some(t) = self.part(k, test) { let (y, no, _) = self.test(t); if let Some(h) = heads.last() { self.connect(no, *h); } self.b.ends = y; },
                _ => { self.eval(k); }
            }
        }
        if let Some(w) = what {
            if let Form::Pair { .. } = self.form(w) { self.element(w, p, ANY); } else { let v = self.eval(w); let any = self.path(&[ANY]); self.link(v, p, How::Write, any, true); }
            let s = self.span(self.core(w));
            self.settle(s, NodeKind::Step);
        }
        self.close();
        let round = std::mem::take(&mut self.b.ends);
        if let Some(h) = heads.last() { self.connect(round, *h); }
        self.b.ends = heads.first().map(|h| End { node: *h, certain: true, early: false, fact: 0 }).into_iter().collect();
        p
    }
    pub(super) fn switch(&mut self, n: Syn, init: Part, subject: Part, alias: Part, body: Part, how: Cases) -> u32 {
        let labels = self.labels(n);
        self.open();
        if let Some(i) = self.part(n, init) { self.run(i); }
        let on = self.parts(n, subject);
        let mut value = NONE;
        for k in &on { value = self.eval(*k); }
        if let Some(k) = on.last() { let s = self.span(self.core(*k)); self.settle(s, NodeKind::Step); }
        let holder = if body == Part::Missing { Some(n) } else { self.part(n, body) };
        let Some(holder) = holder else { self.close(); return NONE };
        let cases: Vec<Syn> = self.live(holder).into_iter().filter(|k| matches!(self.form(*k), Form::Case { .. } | Form::Otherwise)).collect();
        for c in &cases { self.hoist(*c); }
        let alias = self.part(n, alias);
        self.b.frames.push(Frame::Leave { labels, any: how.breaks, breaks: vec![], falls: vec![], values: vec![] });
        let (mut next, mut fall, mut after, mut other, mut values) = (std::mem::take(&mut self.b.ends), vec![], vec![], None, vec![]);
        for c in cases {
            self.open();
            let mut tests: Vec<usize> = vec![];
            let mut yes = vec![];
            let s = self.span(c);
            if let Form::Case { test, guard, binds } = self.form(c) {
                let list = self.parts(c, test);
                tests.extend(list.iter().map(|k| k.id()));
                self.b.ends = next.clone();
                if binds {
                    let Some(t) = list.first().copied() else { self.close(); continue };
                    let g = self.part(c, guard).or_else(|| self.part(t, guard));
                    tests.extend(g.map(|g| g.id()));
                    let s = self.span(t);
                    self.node(s, NodeKind::Test);
                    let asked = self.about(&on, t);
                    let ends = std::mem::take(&mut self.b.ends);
                    let (y, mut no) = self.answers(ends, asked);
                    self.b.ends = y;
                    let k: Vec<Syn> = self.live(t).into_iter().filter(|k| Some(k.id()) != g.map(|g| g.id())).collect();
                    let all = match k[..] { [] => self.text(t).starts_with('_'), [k] => self.takes_all(k), _ => false };
                    if self.form(t) == Form::Pass { for k in k { self.bind(k, value, How::Same, 0, true, self.usual()); } } else { self.bind(t, value, How::Same, 0, true, self.usual()); }
                    if all { no.clear(); }
                    if let Some(g) = g { let k = if let Form::ElseIf { test, .. } = self.form(g) { self.part(g, test).unwrap_or(g) } else { g }; let (y, f, _) = self.test(k); self.b.ends = y; no.extend(f); }
                    yes = std::mem::take(&mut self.b.ends);
                    next = no;
                } else if how.complete {
                    // Go's `select` waits for whichever comes first.
                    for t in &list { self.run(*t); }
                    yes = std::mem::take(&mut self.b.ends);
                } else {
                    let list: Vec<Syn> = list.into_iter().flat_map(|t| if self.form(t) == (Form::Build { list: true }) { self.live(t) } else { vec![t] }).collect();
                    for t in &list {
                        if on.is_empty() { let (y, f, _) = self.test(*t); yes.extend(y); self.b.ends = f; } else { self.eval(*t); let s = self.span(self.core(*t)); self.settle(s, NodeKind::Test); let asked = self.about(&on, *t); let ends = std::mem::take(&mut self.b.ends); let (y, f) = self.answers(ends, asked); yes.extend(y); self.b.ends = f; }
                    }
                    next = std::mem::take(&mut self.b.ends);
                }
            } else {
                let mut w = c.walk();
                let s = c.children(&mut w).next().map_or(s, |k| self.span(k));
                self.b.ends = std::mem::take(&mut fall);
                other = Some(self.node(s, NodeKind::Test));
                yes.append(&mut self.b.ends);
            }
            self.b.ends = yes;
            self.b.ends.append(&mut fall);
            if let Some(a) = alias { let s = self.span(a); self.here(s); self.bind(a, value, How::Same, 0, true, Mode::New); }
            let rest: Vec<Syn> = self.live(c).into_iter().filter(|k| !tests.contains(&k.id())).collect();
            let v = self.steps(&rest);
            values.push(v);
            if let Some(k) = rest.last() { self.arm(*k); }
            self.close();
            if how.fall { fall = std::mem::take(&mut self.b.ends); } else {
                after.append(&mut self.b.ends);
                if let Some(Frame::Leave { falls, .. }) = self.b.frames.last_mut() { fall = std::mem::take(falls); }
            }
        }
        match other { Some(d) if !(how.complete && next.is_empty()) => self.connect(next, d), _ if how.complete => {} _ => after.append(&mut next) }
        if let Some(Frame::Leave { breaks, .. }) = self.b.frames.pop() { after.extend(breaks); }
        after.append(&mut fall);
        self.b.ends = after;
        self.close();
        self.either(n, values.into_iter())
    }
    /// What one case of a `switch` asks of its subject.
    fn about(&mut self, on: &[Syn], case: Syn) -> Option<Asked> {
        let [on] = on else { return None };
        let is = vec![Const::read(self.text(case))?];
        let (var, path) = self.kept(*on)?;
        Some(Asked { var, path, is, holds: true, other: false })
    }
    /// Does a pattern match whatever it gets?
    pub(super) fn takes_all(&self, k: Syn) -> bool {
        match self.form(k) { Form::Name => !(self.w.flow.constant)(self.text(k)), Form::Dotted => self.kids(k).len() == 1, Form::Pass => self.live(k).iter().all(|k| self.takes_all(*k)), _ => false }
    }

    // ---- Errors ----
    pub(super) fn attempt(&mut self, n: Syn, body: Part) {
        let inner = self.part(n, body);
        let k = self.live(n);
        let of = |f: fn(&Form) -> bool| k.iter().copied().filter(|k| f(&self.form(*k)) && Some(k.id()) != inner.map(|b| b.id())).collect::<Vec<_>>();
        let (catches, other, last) = (of(|f| matches!(f, Form::Catch { .. })), of(|f| *f == Form::Otherwise), of(|f| *f == Form::Finally));
        if !last.is_empty() { self.b.frames.push(Frame::Finally { waiting: vec![] }); }
        if !catches.is_empty() { self.b.frames.push(Frame::Handler { ends: vec![], values: vec![] }); }
        if let Some(b) = inner { self.run(b); }
        let caught = if catches.is_empty() { None } else { self.b.frames.pop() };
        for k in other { self.run(k); }
        if let Some(Frame::Handler { ends, values }) = caught {
            let mut after = std::mem::replace(&mut self.b.ends, ends);
            let thrown = self.joint();
            let unseen = self.b.ends.iter().any(|e| e.early);
            for (v, sure) in &values { self.link(*v, thrown, How::Same, 0, *sure); }
            for c in catches {
                let Form::Catch { target, test } = self.form(c) else { continue };
                self.open();
                let (mut t, test) = (self.part(c, target), self.part(c, test));
                let mut skip: Vec<usize> = [t, test].iter().flatten().map(|k| k.id()).collect();
                let mut no = vec![];
                if let Some(e) = test {
                    // `except E as e` holds both.
                    let what = if self.form(e) == Form::Every { let k = self.live(e); t = t.or(k.get(1).copied()); k.first().copied() } else { Some(e) };
                    if let Some(w) = what { self.eval(w); }
                    let s = self.span(e);
                    self.node(s, NodeKind::Test);
                    no = self.b.ends.clone();
                }
                if let Some(t) = t {
                    skip.push(t.id());
                    let s = self.span(t);
                    if test.is_none() { self.node(s, NodeKind::Step); }
                    let first = self.v.places.len();
                    self.bind(t, thrown, How::Same, 0, test.is_none(), self.usual());
                    if unseen { let v = &self.v.places; self.outside.extend((first..v.len()).filter(|p| v[*p].span == s).map(|p| p as u32)); }
                }
                let rest: Vec<Syn> = self.live(c).into_iter().filter(|k| !skip.contains(&k.id())).collect();
                self.steps(&rest);
                self.close();
                after.append(&mut self.b.ends);
                self.b.ends = no;
            }
            self.leave(Jump::Fail, vec![(thrown, true)]);
            self.b.ends = after;
        }
        let Some(last) = last.first().copied() else { return };
        let Some(Frame::Finally { waiting }) = self.b.frames.pop() else { return };
        // A copy for each way to get there, because each goes on elsewhere.
        if !self.b.ends.is_empty() || waiting.is_empty() { self.eval(last); }
        let normal = std::mem::take(&mut self.b.ends);
        for (j, ends, values) in waiting {
            self.b.ends = ends;
            self.eval(last);
            self.leave(j, values);
        }
        self.b.ends = normal;
    }
    pub(super) fn with(&mut self, n: Syn, items: Part, body: Part) {
        let list = self.part(n, items).map_or(vec![], |i| self.live(i));
        for i in list {
            let c = self.core(i);
            if self.form(c) == Form::Every {
                let k = self.live(c);
                let v = k.first().map_or(NONE, |k| self.eval(*k));
                let s = self.span(c);
                self.b.fails = true;
                self.node(s, NodeKind::Step);
                for k in k.iter().skip(1) { self.bind(*k, v, How::Call, 0, false, Mode::Set); }
            } else { self.run(c); }
        }
        self.b.frames.push(Frame::Handler { ends: vec![], values: vec![] });
        if let Some(b) = self.part(n, body) { self.run(b); }
        let Some(Frame::Handler { ends, values }) = self.b.frames.pop() else { return };
        // Leaving may swallow the error.
        self.b.ends.extend(ends.iter().map(|e| End { certain: false, ..*e }));
        self.jump(Jump::Fail, ends, values);
    }
}
