//! Which type an expression of `HoldFact` has. This is all that is known of
//! types without a compiler: what is written down, what follows from it, and
//! what the `library` of a language says of its own types. How types and
//! expressions are spelled is told in `syntax-kit`'s `types`.

pub(crate) mod library;

use super::resolve::{Found, Project, Want};
use aperture_model::*;

/// Further than this an answer is a circle, or nobody's idea of an answer.
pub(crate) const DEEP: Limit = Limit::new("type_steps", 12, "Steps from expression to expression to find a type; beyond, it stays unknown.").within(1, 100).indexed();

/// A type by where it is defined, or any other definition with parts.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Kind { pub file: u32, pub def: u32 }
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Ty {
    /// One of the project's, with what it is made for.
    Def(Kind, Vec<Ty>),
    /// None of the project's, by its last name.
    Lib(String, Vec<Ty>),
    Row(Vec<Ty>), Fn(Vec<Ty>, Box<Ty>), Any(Vec<Ty>),
    /// In rules: a part of what a type is made for, the type itself, and what
    /// the function given to a call gives back.
    Arg(usize), Itself, Back,
    Unknown,
}
/// Where an expression stands, and what the names of types there stand for.
#[derive(Clone, Copy)]
pub(crate) struct At<'a> { pub file: u32, pub def: u32, pub made: &'a [(String, Ty)] }
/// What has been read of an expression so far.
enum Val<'e> { Path(&'e str), Is(Ty), Member(Ty, &'e str) }

/// The end of the name that `s` starts with.
fn word(s: &str) -> usize { s.find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$' | '/' | '-' | '#'))).unwrap_or(s.len()) }
fn closing(s: &str) -> usize {
    let mut open = 0;
    for (i, c) in s.char_indices() { match c { '(' | '<' | '[' | '{' => open += 1, ')' | '>' | ']' | '}' => { open -= 1; if open == 0 { return i; } } _ => {} } }
    s.len().saturating_sub(1)
}
impl Ty {
    pub fn known(&self) -> bool { !matches!(self, Ty::Unknown) }
    /// Reads one type and leaves the rest; `name` finds what a name means.
    fn read(s: &mut &str, name: &mut dyn FnMut(&str, Vec<Ty>) -> Ty) -> Ty {
        let mut all = vec![Self::one(s, name)];
        while let Some(r) = s.strip_prefix('|') { *s = r; all.push(Self::one(s, name)); }
        if all.len() == 1 { all.remove(0) } else { all.retain(Ty::known); if all.is_empty() { Ty::Unknown } else { Ty::Any(all) } }
    }
    fn several(s: &mut &str, name: &mut dyn FnMut(&str, Vec<Ty>) -> Ty) -> Vec<Ty> {
        let mut out = vec![];
        *s = &s[1..];
        while !s.is_empty() && !s.starts_with([')', '>']) { out.push(Self::read(s, name)); if let Some(r) = s.strip_prefix(',') { *s = r; } else { break; } }
        *s = s.get(1..).unwrap_or("");
        out
    }
    fn one(s: &mut &str, name: &mut dyn FnMut(&str, Vec<Ty>) -> Ty) -> Ty {
        if let Some(r) = s.strip_prefix('?') { *s = r; return Ty::Unknown; }
        if s.starts_with('(') { return Ty::Row(Self::several(s, name)); }
        if s.starts_with("fn(") { *s = &s[2..]; let v = Self::several(s, name); return Ty::Fn(v, Box::new(Self::one(s, name))); }
        if s.starts_with('{') { let n = closing(s); let t = name(&s[..n + 1], vec![]); *s = &s[n + 1..]; return t; }
        if let Some(r) = s.strip_prefix("[]") { *s = r; return name("[]", vec![]); }
        let from = usize::from(s.starts_with(['\'', '$']));
        let n = from + s[from..].find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$' | '/' | '-'))).unwrap_or(s.len() - from);
        if n == 0 { *s = ""; return Ty::Unknown; }
        let w = &s[..n];
        *s = &s[n..];
        let args = if s.starts_with('<') { Self::several(s, name) } else { vec![] };
        name(w, args)
    }
    pub fn rule(mut s: &str) -> Ty {
        Self::read(&mut s, &mut |n, args| match n { "$" => Ty::Back, "Self" => Ty::Itself, "?" => Ty::Unknown, n => match n.parse() { Ok(i) => Ty::Arg(i), _ => Ty::Lib(n.into(), args) } })
    }
}

impl Project {
    pub(super) fn held(&self, file: u32, of: u32, name: &str) -> Option<&str> {
        self.facts(file)?.held(of, name)
    }
    pub(super) fn a_type(&self, v: &[Found]) -> Option<Kind> {
        // One name for a class and for its interface: the first will do.
        v.iter().find_map(|x| match *x { Found::Def(file, def) if { let k = self.def(file, def).kind; k.is_type() || k == SymbolKind::EnumMember } => Some(Kind { file, def }), _ => None })
    }
    /// The names that a type is written with, `<K, V>`, and what they are here.
    fn made(&self, k: Kind, args: &[Ty]) -> Vec<(String, Ty)> {
        if args.is_empty() { return vec![]; }
        let d = self.def(k.file, k.def);
        let Some(s) = d.signature.find(d.name).map(|i| &d.signature[i + d.name.len()..]).filter(|s| s.starts_with(['<', '['])) else { return vec![] };
        let (mut open, mut from, mut names) = (0, 1, vec![]);
        for (i, c) in s.char_indices() {
            match c { '<' | '[' | '(' => open += 1, '>' | ']' | ')' => open -= 1, _ => {} }
            if c == ',' && open == 1 || open == 0 { names.push(s[from..i].trim()); from = i + 1; }
            if open == 0 { break; }
        }
        names.into_iter().filter(|n| !n.starts_with('\'')).map(|n| n[..n.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(n.len())].to_string()).zip(args.iter().cloned()).collect()
    }
    /// A type as it is spelled at some place.
    fn spelled(&self, at: At, s: &mut &str, depth: u8) -> Ty {
        Ty::read(s, &mut |n, mut args| {
            if let Some(d) = n.strip_prefix('{') { return d.trim_end_matches('}').parse().map_or(Ty::Unknown, |def| Ty::Def(Kind { file: at.file, def }, vec![])); }
            if let Some(v) = n.strip_prefix('\'') { 
                let path = v.replace('/', ".");
                return match self.value(at, &path, depth + 1) {
                    // A function by its name.
                    Ty::Unknown => match self.given(&self.path(at, &path, depth), &[], &[], depth + 1) { Ty::Unknown => Ty::Unknown, r => Ty::Fn(vec![], Box::new(r)) },
                    t => t,
                };
            }
            if let Some(t) = n.strip_prefix('$') { return at.made.iter().find(|m| m.0 == t).map(|m| m.1.clone()).filter(Ty::known).or_else(|| args.into_iter().next()).unwrap_or(Ty::Unknown); }
            if n == "At" && args.len() == 2 {
                let key = args.pop();
                let of = args.pop().unwrap_or(Ty::Unknown);
                return match key { Some(Ty::Lib(k, _)) => if k == "[]" { self.element(&of, "[]", depth + 1) } else { self.part(&of, &k, depth + 1) }, _ => Ty::Unknown };
            }
            if n == "[]" { return Ty::Lib(n.into(), vec![]); }
            self.type_called(at, n, args, depth)
        })
    }
    fn type_called(&self, at: At, n: &str, args: Vec<Ty>, depth: u8) -> Ty {
        let segs: Vec<&str> = n.split('/').collect();
        if matches!(segs[0], "Self" | "this" | "self") {
            // An `impl` block says what it is for, and with which bounds.
            let mut c = (at.def != NONE).then_some(at.def);
            while let Some(d) = c.filter(|d| self.def(at.file, *d).kind != SymbolKind::Impl) { c = self.def(at.file, d).parent; }
            let own = c.filter(|_| depth < self.deep).and_then(|d| Some((d, self.held(at.file, d, "")?))).map(|(def, h)| self.value(At { file: at.file, def: self.def(at.file, def).parent.unwrap_or(NONE), made: at.made }, h, depth + 1)).filter(Ty::known);
            let me = match own {
                Some(Ty::Def(k, _)) if !at.made.is_empty() => Ty::Def(k, at.made.iter().map(|m| m.1.clone()).collect()),
                Some(t) => t,
                None => { let Some(k) = self.this_type(at.file, at.def) else { return Ty::Unknown }; Ty::Def(k, at.made.iter().map(|m| m.1.clone()).collect()) }
            };
            return segs[1..].iter().fold(me, |t, s| self.part(&t, s, depth + 1));
        }
        let last = segs[segs.len() - 1];
        let v = if segs.len() == 1 { self.scope(at.file, n, at.def) } else {
            let by = if self.facts(at.file).is_some_and(|x| x.lang() == "rust") { "::" } else { "." };
            self.by_path(at.file, at.def, &segs[..segs.len() - 1].join(by), last, depth + 1).unwrap_or_default()
        };
        match self.a_type(&v).or_else(|| self.renamed(&v, depth + 1)) { Some(k) => Ty::Def(k, args), None if v.is_empty() || !last.is_empty() => Ty::Lib(last.into(), args), None => Ty::Unknown }
    }
    /// What an expression gives.
    pub(crate) fn value(&self, at: At, e: &str, depth: u8) -> Ty {
        if depth >= self.deep { return Ty::Unknown; }
        let mut s = e;
        let mut v = if let Some(r) = s.strip_prefix(':') { s = r; Val::Is(self.spelled(at, &mut s, depth)) } else {
            let n = word(s);
            if n == 0 { return Ty::Unknown; }
            s = &s[n..];
            if matches!(&e[..n], "this" | "self" | "cls" | "Self") { Val::Is(self.type_called(at, "this", vec![], depth)) } else { Val::Path(&e[..n]) }
        };
        let mut args: Vec<Ty> = vec![];
        while !s.is_empty() {
            let sep = if s.starts_with("::") { 2 } else if s.starts_with('.') { 1 } else { 0 };
            if sep > 0 {
                let n = word(&s[sep..]);
                if n == 0 { return Ty::Unknown; }
                let m = &s[sep..sep + n];
                let here = e.len() - s.len() + sep + n;
                s = &s[sep + n..];
                v = match v {
                    Val::Path(p) => match self.path_value(at, p, depth) { Ty::Unknown => Val::Path(&e[..here]), t => Val::Member(t, m) },
                    v => Val::Member(self.settle(at, v, depth), m),
                };
            } else if s.starts_with('<') {
                let mut r = s;
                args = Ty::several(&mut r, &mut |n, a| if n.starts_with(['{', '\'', '$', '[']) || n == "At" { Ty::Unknown } else { self.type_called(at, n, a, depth + 1) });
                s = r;
            } else if s.starts_with('(') {
                let n = closing(s);
                let back = s[1..n].strip_prefix('=').map(|b| self.value(at, b, depth + 1));
                s = &s[n + 1..];
                v = Val::Is(self.called(at, v, &std::mem::take(&mut args), back, depth));
            } else if s.starts_with('[') {
                let n = closing(s);
                let k = &s[1..n];
                // `New[string](3)` in Go: what the function is made for.
                if s[n + 1..].starts_with('(') && let Val::Path(p) = v && self.path(at, p, depth).iter().any(|x| matches!(x, Found::Def(f, d) if self.def(*f, *d).kind.is_callable())) {
                    if k != "*" { args = Ty::several(&mut &*format!("<{k}>"), &mut |n, a| self.type_called(at, n, a, depth + 1)); }
                    s = &s[n + 1..];
                    continue;
                }
                let of = self.settle(at, v, depth);
                s = &s[n + 1..];
                v = Val::Is(match k.parse::<usize>() { Ok(i) => self.nth(&of, i, depth), _ => self.element(&of, if k.is_empty() { "[]" } else { "[*]" }, depth) });
            } else if let Some(r) = s.strip_prefix('?') {
                let of = self.settle(at, v, depth);
                s = r;
                v = Val::Is(self.settled(&of, depth));
            } else if let Some(r) = s.strip_prefix('@') {
                let n = r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len());
                let t = self.taken(at, v, r[..n].parse().unwrap_or(0), depth);
                s = &r[n..];
                v = Val::Is(t);
            } else if let Some(r) = s.strip_prefix('#') {
                let n = r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len());
                s = &r[n..];
                v = Val::Is(match self.settle(at, v, depth) { Ty::Fn(mut p, _) => { let i = r[..n].parse().unwrap_or(0); if i < p.len() { p.swap_remove(i) } else { Ty::Unknown } } _ => Ty::Unknown });
            } else { return Ty::Unknown; }
            if let Val::Is(Ty::Unknown) = v { return Ty::Unknown; }
        }
        self.settle(at, v, depth)
    }
    fn settle(&self, at: At, v: Val, depth: u8) -> Ty { match v { Val::Is(t) => t, Val::Path(p) => self.path_value(at, p, depth), Val::Member(t, m) => self.part(&t, m, depth + 1) } }
    fn path(&self, at: At, p: &str, depth: u8) -> Vec<Found> {
        match p.rfind(['.', ':']) { Some(i) => self.by_path(at.file, at.def, p[..i].trim_end_matches(':'), &p[i + 1..], depth + 1).unwrap_or_default(), None => self.scope(at.file, p, at.def) }
    }
    /// What a variable, here or in another file, holds.
    fn path_value(&self, at: At, p: &str, depth: u8) -> Ty {
        if depth >= self.deep { return Ty::Unknown; }
        for x in self.path(at, p, depth) {
            let Found::Def(f, d) = x else { continue };
            let def = self.def(f, d);
            if def.kind == SymbolKind::EnumMember && let Some(p) = def.parent { return Ty::Def(Kind { file: f, def: p }, vec![]); }
            if def.kind.is_type() { return Ty::Unknown; }
            let of = def.parent.unwrap_or(NONE);
            if let Some(h) = self.held(f, of, def.name) { let t = self.value(At { file: f, def: of, made: &[] }, h, depth + 1); if t.known() { return t; } }
        }
        Ty::Unknown
    }
    /// What several definitions of a function give back, if it is one thing.
    fn given(&self, v: &[Found], made: &[(String, Ty)], args: &[Ty], depth: u8) -> Ty {
        let mut out = Ty::Unknown;
        if depth >= self.deep { return out; }
        for x in v {
            let Found::Def(f, d) = *x else { continue };
            let def = self.def(f, d);
            let parent = |t: SymbolKind| def.parent.map(|p| Ty::Def(Kind { file: f, def: p }, if t == SymbolKind::Constructor { args.to_vec() } else { vec![] }));
            let one = match def.kind {
                k if k.is_type() => Ty::Def(Kind { file: f, def: d }, args.to_vec()),
                k @ (SymbolKind::Constructor | SymbolKind::EnumMember) => parent(k).unwrap_or(Ty::Unknown),
                _ => match self.held(f, d, "") {
                    // `New[Row]()` says what the function is made for.
                    Some(h) if !args.is_empty() => { let mut all = self.made(Kind { file: f, def: d }, args); all.extend_from_slice(made); self.value(At { file: f, def: d, made: &all }, h, depth + 1) }
                    Some(h) => self.value(At { file: f, def: d, made }, h, depth + 1),
                    // Something that holds a function.
                    None => match self.held(f, def.parent.unwrap_or(NONE), def.name).map(|h| self.value(At { file: f, def: def.parent.unwrap_or(NONE), made }, h, depth + 1)) { Some(Ty::Fn(_, r)) => *r, _ => Ty::Unknown },
                },
            };
            if !one.known() || out.known() && out != one { return Ty::Unknown; }
            out = one;
        }
        out
    }
    fn called(&self, at: At, v: Val, args: &[Ty], back: Option<Ty>, depth: u8) -> Ty {
        match v {
            Val::Is(Ty::Fn(_, r)) => *r,
            Val::Is(_) => Ty::Unknown,
            Val::Path(p) => {
                let found = self.path(at, p, depth);
                if found.is_empty() {
                    let name = p.rsplit(['.', ':']).next().unwrap_or(p);
                    if let Some(g) = self.library(at.file).and_then(|l| l.function(name)).and_then(|r| r.gives.as_ref()) { return self.filled(g, &Ty::Lib(name.into(), args.to_vec()), back.as_ref(), depth); }
                    // `Vec::new()`, `HashMap::with_capacity(9)`.
                    if let Some((t, m)) = p.rsplit_once("::") && (m == "new" || m.starts_with("with_") || m.starts_with("from")) && let Some(t) = t.rsplit("::").next() && t.starts_with(char::is_uppercase) { return Ty::Lib(t.into(), vec![]); }
                }
                match self.path_value(at, p, depth) { Ty::Fn(_, r) => *r, _ => self.given(&found, &[], args, depth) }
            }
            Val::Member(t, m) => self.method(&t, m, args, back.as_ref(), depth),
        }
    }
    fn method(&self, t: &Ty, m: &str, args: &[Ty], back: Option<&Ty>, depth: u8) -> Ty {
        if depth >= self.deep { return Ty::Unknown; }
        if let Ty::Any(v) = t { return v.iter().map(|t| self.method(t, m, args, back, depth + 1)).find(Ty::known).unwrap_or(Ty::Unknown); }
        if let Some((k, made, found)) = self.members(t, m, Want::Call, depth).into_iter().next() {
            let made = self.made(k, &made);
            let r = self.given(&found.into_iter().map(|(f, d)| Found::Def(f, d)).collect::<Vec<_>>(), &made, args, depth + 1);
            return if r.known() { r } else { Ty::Unknown };
        }
        if let Some(g) = self.rule(t, m).and_then(|r| r.gives.as_ref()) { return self.filled(g, t, back, depth); }
        if let Some(t) = self.inner(t, depth) { return self.method(&t, m, args, back, depth + 1); }
        match self.wild(t, m) { Some(g) => self.filled(g, t, back, depth), None => match self.part(t, m, depth + 1) { Ty::Fn(_, r) => *r, _ => Ty::Unknown } }
    }
    fn library(&self, file: u32) -> Option<&library::Library> { self.libraries.get(self.files[file as usize].lang?) }
    /// A type's own rule. All languages are asked, since a type does not say
    /// whose it is and the names hardly meet.
    fn rule(&self, t: &Ty, m: &str) -> Option<&library::Rule> { let Ty::Lib(n, _) = t else { return None }; self.libraries.iter().find_map(|l| l.member(n, m)) }
    fn wild(&self, t: &Ty, m: &str) -> Option<&Ty> { t.known().then(|| self.libraries.iter().find_map(|l| l.member("*", m))).flatten().and_then(|r| r.gives.as_ref()) }
    /// What a type stands for: `Arc<Store>` for a store, a name for what it
    /// names, a guard for what it guards.
    fn inner(&self, t: &Ty, depth: u8) -> Option<Ty> {
        if depth >= self.deep { return None; }
        match t {
            Ty::Lib(n, args) if n == "ReturnType" => match args.first()? { Ty::Fn(_, r) => Some((**r).clone()), _ => None },
            Ty::Lib(n, args) => args.get(self.libraries.iter().find_map(|l| l.inner(n))?).cloned(),
            Ty::Def(k, args) => {
                let made = self.made(*k, args);
                let of = |file: u32, def: u32| self.held(file, def, "").map(|h| self.value(At { file, def, made: &made }, h, depth + 1)).filter(|x| x.known() && x != t);
                if self.def(k.file, k.def).kind == SymbolKind::TypeAlias { return of(k.file, k.def); }
                // `impl Deref for Guard { type Target = Store; }`.
                self.owned(*k, "Target").iter().find_map(|(f, d)| of(*f, *d))
            }
            _ => None,
        }
    }
    fn filled(&self, rule: &Ty, me: &Ty, back: Option<&Ty>, depth: u8) -> Ty {
        let next = |t: &Ty| self.filled(t, me, back, depth);
        match rule {
            Ty::Arg(i) => match me { Ty::Lib(_, a) | Ty::Def(_, a) => a.get(*i).cloned().unwrap_or(Ty::Unknown), _ => Ty::Unknown },
            Ty::Itself => me.clone(),
            Ty::Back => back.cloned().unwrap_or(Ty::Unknown),
            Ty::Lib(n, a) if n == "At" => match (a.first().map(next), a.get(1)) { (Some(t), Some(Ty::Lib(k, _))) if k == "[]" => self.element(&t, "[]", depth + 1), (Some(t), _) => self.settled(&t, depth + 1), _ => Ty::Unknown },
            Ty::Lib(n, a) => Ty::Lib(n.clone(), a.iter().map(next).collect()),
            Ty::Row(a) => Ty::Row(a.iter().map(next).collect()),
            Ty::Fn(a, r) => Ty::Fn(a.iter().map(next).collect(), Box::new(next(r))),
            t => t.clone(),
        }
    }
    /// The function that a call takes as its `i`th argument.
    fn taken(&self, at: At, v: Val, i: usize, depth: u8) -> Ty {
        let of = |v: &[(u32, u32)], made: &[(String, Ty)]| v.iter().find_map(|(f, d)| {
            let t = self.value(At { file: *f, def: *d, made }, self.held(*f, *d, &format!("@{i}"))?, depth + 1);
            Some(self.function(t, depth))
        }).unwrap_or(Ty::Unknown);
        match v {
            Val::Is(Ty::Fn(p, _)) => p.get(i).cloned().map_or(Ty::Unknown, |t| self.function(t, depth)),
            Val::Is(_) => Ty::Unknown,
            Val::Path(p) => of(&self.path(at, p, depth).into_iter().filter_map(|x| match x { Found::Def(f, d) => Some((f, d)), _ => None }).collect::<Vec<_>>(), &[]),
            Val::Member(t, m) => {
                if let Some((k, made, found)) = self.members(&t, m, Want::Call, depth).into_iter().next() {
                    return match of(&found, &self.made(k, &made)) { Ty::Unknown => match self.part(&t, m, depth + 1) { Ty::Fn(p, _) => p.get(i).cloned().map_or(Ty::Unknown, |t| self.function(t, depth)), _ => Ty::Unknown }, t => t };
                }
                if let Some(r) = self.rule(&t, m) { return r.takes.get(i).map_or(Ty::Unknown, |r| self.filled(r, &t, None, depth)); }
                match self.inner(&t, depth) { Some(t) => self.taken(at, Val::Member(t, m), i, depth + 1), None => Ty::Unknown }
            }
        }
    }
    /// A name for the type of a function is one too.
    fn function(&self, t: Ty, depth: u8) -> Ty {
        match t { Ty::Fn(..) => t, Ty::Any(v) => v.into_iter().map(|t| self.function(t, depth)).find(Ty::known).unwrap_or(Ty::Unknown), t => match self.inner(&t, depth) { Some(t) if depth < self.deep => self.function(t, depth + 1), _ => Ty::Unknown } }
    }
    fn nth(&self, t: &Ty, i: usize, depth: u8) -> Ty {
        match t {
            Ty::Row(v) => v.get(i).cloned().unwrap_or(Ty::Unknown),
            Ty::Any(v) => v.iter().map(|t| self.nth(t, i, depth)).find(Ty::known).unwrap_or(Ty::Unknown),
            t => match self.inner(t, depth) { Some(t) if depth < self.deep => self.nth(&t, i, depth + 1), _ => self.element(t, "[]", depth) },
        }
    }
    fn element(&self, t: &Ty, how: &str, depth: u8) -> Ty {
        if depth >= self.deep { return Ty::Unknown; }
        match t {
            Ty::Any(v) => v.iter().map(|t| self.element(t, how, depth + 1)).find(Ty::known).unwrap_or(Ty::Unknown),
            Ty::Row(v) => if v.windows(2).all(|w| w[0] == w[1]) { v.first().cloned().unwrap_or(Ty::Unknown) } else { Ty::Unknown },
            t => {
                if let Some(g) = self.rule(t, how).or_else(|| if how == "[*]" { self.rule(t, "[]") } else { None }).and_then(|r| r.gives.as_ref()) { return self.filled(g, t, None, depth); }
                if let Some(i) = self.inner(t, depth) { return self.element(&i, how, depth + 1); }
                // `impl Iterator for Rows { type Item = Row; }`.
                if let Ty::Def(k, args) = t {
                    let made = self.made(*k, args);
                    for (f, d) in self.owned(*k, "Item") { if let Some(h) = self.held(*f, *d, "") { return self.value(At { file: *f, def: *d, made: &made }, h, depth + 1); } }
                }
                Ty::Unknown
            }
        }
    }
    fn settled(&self, t: &Ty, depth: u8) -> Ty {
        if let Some(g) = self.rule(t, "?").and_then(|r| r.gives.as_ref()) { return self.filled(g, t, None, depth); }
        match self.inner(t, depth) { Some(i) if depth < self.deep && matches!(t, Ty::Def(k, _) if self.def(k.file, k.def).kind == SymbolKind::TypeAlias) => self.settled(&i, depth + 1), _ => t.clone() }
    }
    /// The type of a field, own or inherited, or of what is computed for one.
    fn part(&self, t: &Ty, name: &str, depth: u8) -> Ty {
        if depth >= self.deep { return Ty::Unknown; }
        match t {
            Ty::Any(v) => v.iter().map(|t| self.part(t, name, depth + 1)).find(Ty::known).unwrap_or(Ty::Unknown),
            Ty::Row(v) => name.parse::<usize>().ok().and_then(|i| v.get(i)).cloned().unwrap_or(Ty::Unknown),
            Ty::Def(k, args) => {
                let made = self.made(*k, args);
                let own = self.held(k.file, k.def, name).map(|h| (k.file, k.def, h)).or_else(|| self.holders(*k).iter().find_map(|(f, d)| Some((*f, *d, self.held(*f, *d, name)?))));
                if let Some((file, def, h)) = own { return self.value(At { file, def, made: &made }, h, depth + 1); }
                if let Some(t) = self.inner(t, depth) { let p = self.part(&t, name, depth + 1); if p.known() { return p; } }
                for b in self.bases(*k) { let p = self.part(&Ty::Def(*b, vec![]), name, depth + 1); if p.known() { return p; } }
                match self.members(t, name, Want::Value, depth).into_iter().next() { Some((k, a, v)) => { let made = self.made(k, &a); self.given(&v.into_iter().map(|(f, d)| Found::Def(f, d)).collect::<Vec<_>>(), &made, &[], depth + 1) } None => Ty::Unknown }
            }
            t => {
                if let Some(g) = self.rule(t, name).and_then(|r| r.gives.as_ref()) { return self.filled(g, t, None, depth); }
                match self.inner(t, depth) { Some(t) => self.part(&t, name, depth + 1), None => Ty::Unknown }
            }
        }
    }
    /// The definitions of a member, with the type that has them.
    pub(crate) fn members(&self, t: &Ty, name: &str, want: Want, depth: u8) -> Vec<(Kind, Vec<Ty>, Vec<(u32, u32)>)> {
        if depth >= self.deep { return vec![]; }
        match t {
            Ty::Any(v) => v.iter().flat_map(|t| self.members(t, name, want, depth + 1)).collect(),
            Ty::Def(k, args) => {
                let v = self.inherited(*k, name, want, 6, false);
                if !v.is_empty() { return vec![(*k, args.clone(), v)]; }
                self.inner(t, depth).map_or(vec![], |t| self.members(&t, name, want, depth + 1))
            }
            Ty::Lib(n, _) if self.rule(t, name).is_none() => {
                // `impl Key for u64`.
                let v = self.outside_members(n, name);
                if let Some(x) = v.first() { return vec![(Kind { file: x.0, def: self.def(x.0, x.1).parent.unwrap_or(x.1) }, vec![], v)]; }
                self.inner(t, depth).map_or(vec![], |t| self.members(&t, name, want, depth + 1))
            }
            _ => vec![],
        }
    }
}
