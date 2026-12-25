//! What each name stands for.

use super::*;

impl<'a> Build<'a> {
    pub(super) fn variable(&mut self, kind: Kind, owner: u32) -> u32 { self.vars.push(Var { owner, kind, shared: false, pointed: false, sets: vec![] }); self.vars.len() as u32 - 1 }
    pub(super) fn lookup(&self, name: &str) -> Option<u32> { self.scopes.iter().rev().filter(|s| !s.private || s.function == self.b.id).find_map(|s| s.names.get(name).copied()) }
    pub(super) fn resolve(&mut self, name: &'a str) -> u32 {
        let v = self.lookup(name).unwrap_or_else(|| self.elsewhere(name));
        if self.vars[v as usize].owner != self.b.id { self.vars[v as usize].shared = true; }
        v
    }
    pub(super) fn elsewhere(&mut self, name: &'a str) -> u32 {
        if let Some(v) = self.outer.get(name) { return *v; }
        let v = self.variable(Kind::Outside, NONE);
        self.outer.insert(name, v);
        v
    }
    pub(super) fn declare(&mut self, name: &'a str, at: Span, kind: Kind) -> u32 {
        let v = match self.declared.get(&at) { Some(v) => *v, None => { let v = self.variable(kind, self.b.id); self.declared.insert(at, v); v } };
        if let Some(s) = self.scopes.last_mut() { s.names.insert(name, v); }
        v
    }
    pub(super) fn open(&mut self) { self.scopes.push(Scope { names: Default::default(), function: self.b.id, private: false }); }
    pub(super) fn close(&mut self) { self.scopes.pop(); }
    /// The names a pattern binds.
    pub(super) fn bound<'t>(&self, n: Syn<'t>, out: &mut Vec<Syn<'t>>) {
        match self.form(n) {
            Form::Name | Form::Shorthand if !(self.w.flow.constant)(self.text(n)) => out.push(n),
            Form::Dotted => if let [k] = self.kids(n)[..] { self.bound(k, out) },
            Form::Pair { value, key } => match self.part(n, value) { Some(v) => self.bound(v, out), None => if let Some(k) = self.part(n, key).filter(|k| self.form(*k) == Form::Shorthand) { out.push(k) } },
            Form::Default { target, .. } => if let Some(t) = self.part(n, target) { self.bound(t, out) },
            Form::Typed { name, .. } => { let skip = self.part(n, name).map(|k| k.id()); for k in self.kids(n) { if Some(k.id()) != skip { self.bound(k, out); } } }
            Form::Build { .. } | Form::Spread | Form::Every | Form::Pass => for k in self.kids(n) { self.bound(k, out); },
            _ => {}
        }
    }
    pub(super) fn declare_all(&mut self, pattern: Syn) {
        let mut names = vec![];
        self.bound(pattern, &mut names);
        for n in names { self.declare(self.text(n), self.span(n), Kind::Variable); }
    }
    /// Declare what a block's statements will declare.
    pub(super) fn hoist(&mut self, block: Syn) {
        let top = self.b.id == 0 && self.scopes.len() <= 2;
        let mut todo = self.kids(block);
        while let Some(k) = todo.pop() {
            match self.form(k) {
                Form::Group | Form::Pass => todo.extend(self.live(k).into_iter().filter(|k| matches!(self.form(*k), Form::Group | Form::Declarations(_) | Form::Declare { .. } | Form::Function { .. } | Form::Class { .. }))),
                Form::Declarations(h) if h == Hoist::Block || h == Hoist::Top && top => for d in self.declarators(k) { if let Form::Declare { target, .. } = self.form(d) { for t in self.parts(d, target) { self.declare_all(t); } } },
                Form::Declare { target, hoist: Hoist::Block, .. } => if let Some(t) = self.part(k, target) { let s = self.span(t); self.declare(self.text(t), s, Kind::Variable); },
                Form::Function { name, named: Named::Block, .. } => if let Some(t) = self.part(k, name) { let s = self.span(t); self.declare(self.text(t), s, Kind::Fixed); },
                Form::Class { name, .. } if !self.w.flow.assigned => if let Some(t) = self.part(k, name) { let s = self.span(t); self.declare(self.text(t), s, Kind::Fixed); },
                _ => {}
            }
        }
    }
    pub(super) fn declarators<'t>(&self, n: Syn<'t>) -> Vec<Syn<'t>> { self.live(n).into_iter().flat_map(|k| if self.form(k) == Form::Group { self.live(k) } else { vec![k] }).collect() }
    /// Declare names that belong to the whole function wherever they stand.
    pub(super) fn whole(&mut self, body: Syn) {
        let (whole, assigned) = (self.w.flow.whole, self.w.flow.assigned);
        if whole.is_empty() && !assigned { return; }
        let mut names: Vec<Syn> = vec![];
        let mut fixed: Vec<Syn> = vec![];
        let mut todo = vec![body];
        while let Some(n) = todo.pop() {
            let f = self.form(n);
            match f {
                Form::Skip | Form::Constant | Form::Name => continue,
                Form::Declarations(Hoist::Function) => for d in self.kids(n) { if let Form::Declare { target, .. } = self.form(d) && let Some(t) = self.part(d, target) { self.bound(t, &mut names); } },
                Form::Each { target, fresh, .. } if matches!(fresh, Fresh::Word(_)) && self.word(n, &[whole]) || assigned && fresh == Fresh::Never => if let Some(t) = self.part(n, target) { self.bound(t, &mut names); },
                Form::Assign { target, .. } if assigned => for t in self.parts(n, target) { self.bound(t, &mut names); },
                Form::Every if assigned => for t in self.kids(n).into_iter().skip(1) { self.bound(t, &mut names); },
                Form::Case { test, .. } if assigned => if let Some(t) = self.part(n, test) { self.bound(t, &mut names); },
                Form::Elsewhere { top } => for k in self.kids(n) {
                    let name = self.text(k);
                    let v = if top { self.scopes[0].names.get(name).copied().unwrap_or_else(|| self.elsewhere(name)) } else {
                        self.scopes.iter().rev().skip(1).filter(|s| s.function != 0 && !s.private).find_map(|s| s.names.get(name).copied()).unwrap_or_else(|| self.elsewhere(name))
                    };
                    self.scopes.last_mut().expect("a scope").names.insert(name, v);
                },
                Form::Function { name, named, .. } => {
                    if assigned && named == Named::Here && let Some(t) = self.part(n, name) { fixed.push(t); }
                    if n.id() != body.id() { continue; }
                }
                Form::Class { name, .. } => {
                    if assigned && let Some(t) = self.part(n, name) { fixed.push(t); }
                    if n.id() != body.id() { continue; }
                }
                _ => {}
            }
            todo.extend(self.kids(n));
        }
        for (list, kind) in [(fixed, Kind::Fixed), (names, Kind::Variable)] {
            for n in list {
                let (name, at) = (self.text(n), self.span(n));
                match self.scopes.last().and_then(|s| s.names.get(name).copied()) {
                    Some(v) => { self.declared.insert(at, v); if kind == Kind::Variable && self.vars[v as usize].kind == Kind::Fixed { self.vars[v as usize].kind = kind; } }
                    None => { self.declare(name, at, kind); }
                }
            }
        }
    }
}
