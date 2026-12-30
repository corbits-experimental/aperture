//! From text to a tree. Knows the shape of a query, and of words only what
//! part of speech they are.
//!
//! There is one way to say each thing. Other ways that people try are also
//! understood where their meaning is plain, but only to refuse the query with
//! the same query in the right words. The tree knows nothing of them.

mod bindings;
use crate::plan::Op;
use crate::relation::Real;
use aperture_model::Limit;
use crate::words::{Was, Words, proper};
use aperture_model::nearest;

/// Where something is written. Two trees are equal wherever they stand.
#[derive(Clone, Copy, Debug, Default)]
pub struct At { pub from: usize, pub to: usize }
impl PartialEq for At { fn eq(&self, _: &At) -> bool { true } }
impl At { pub fn to(self, o: At) -> At { At { from: self.from.min(o.from), to: self.to.max(o.to) } } }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Along { Calls, Execution, Data }
impl Along { pub fn word(self) -> &'static str { match self { Along::Calls => "call", Along::Execution => "execution", Along::Data => "data" } } }

#[derive(Clone, Debug, PartialEq)]
pub struct S { pub at: At, pub x: SetX }
#[derive(Clone, Debug, PartialEq)]
pub enum SetX {
    /// A kind, a definition, or something named in this query.
    Word(String), Text(String), Code(String),
    /// `$X of CODE`.
    Part(String, Box<S>),
    /// `x.function`, `x.file`: what closest around it is one.
    Around(Box<S>, String),
    Or(Vec<S>),
    Where { set: Box<S>, name: Option<String>, cond: Option<Box<C>> },
    Path { along: Along, from: Box<S>, to: Box<S>, avoid: Option<Box<S>> },
}
#[derive(Clone, Debug, PartialEq)]
pub struct C { pub at: At, pub x: CondX }
#[derive(Clone, Debug, PartialEq)]
pub enum How { In, Same, /// With `true` any number of times, at least once.
    Verb(String, bool) }
#[derive(Clone, Debug, PartialEq)]
pub enum CondX {
    And(Vec<C>), Or(Vec<C>), Not(Box<C>),
    Is(S, How, S),
    Compare(E, Op, E), Like(E, String), Flag(S, String),
    Since(S, String, String),
    Path { along: Along, from: S, to: S, avoid: Option<S> },
}
#[derive(Clone, Debug, PartialEq)]
pub struct E { pub at: At, pub x: ExprX }
#[derive(Clone, Debug, PartialEq)]
pub enum ExprX { Number(i64), Real(Real), Text(String), Prop { of: S, word: String, rev: Option<String> }, Count(Option<S>), Sum(Box<E>), Max(Box<E>), Set(S), Route, /// A property and so much more, on the right of a comparison.
    Plus(Box<E>, i64) }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    pub define: Vec<(String, S, At)>, pub find: Vec<(S, Option<String>)>, pub keep: Option<C>, pub group: Vec<E>, pub having: Option<C>,
    /// With `true` the greatest comes first.
    pub sort: Vec<(E, bool)>, pub limit: Option<u64>, pub show: Vec<E>, pub at: Option<String>, pub new: Option<String>, pub gone: Option<String>,
}

/// A mistake, where it is, and what to write instead if that is clear.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem { pub at: At, pub say: String, pub instead: Option<String> }
pub fn wrong(at: At, say: impl Into<String>) -> Problem { Problem { at, say: say.into(), instead: None } }
impl Problem {
    pub fn or(mut self, s: impl Into<String>) -> Self { self.instead = Some(s.into()); self }
    /// The line, a mark below the place, and the message.
    pub fn show(&self, src: &str) -> String {
        let from = (0..=self.at.from.min(src.len())).rev().find(|i| src.is_char_boundary(*i)).unwrap_or(0);
        let start = src[..from].rfind('\n').map_or(0, |i| i + 1);
        let end = src[from..].find('\n').map_or(src.len(), |i| from + i);
        let to = (self.at.to.clamp(from, end)..=end).find(|i| src.is_char_boundary(*i)).unwrap_or(end);
        let pad: String = src[start..from].chars().map(|c| if c == '\t' { '\t' } else { ' ' }).collect();
        let mut s = format!("{}\n{pad}{} {}", &src[start..end], "^".repeat(src[from..to].chars().count().max(1)), self.say);
        if let Some(i) = &self.instead { s += &format!("\ntry:{}{i}", if i.contains('\n') { "\n" } else { " " }); }
        s
    }
}
type P<T> = Result<T, Problem>;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum T { Word(String), Number(i64), MinMagnitude, Real(Real), Date(String), Text(String), Code(String), Hole(String), Sign(&'static str), End }
/// Tokens, mistakes, and signs that have another form here.
pub(crate) fn lex(src: &str) -> (Vec<(T, At)>, Vec<Problem>, Vec<Problem>) {
    let (mut out, mut bad, mut old) = (vec![], vec![], vec![]);
    let b = src.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let from = i;
        let c = src[i..].chars().next().unwrap();
        let run = |from: usize, ok: &dyn Fn(char) -> bool| from + src[from..].chars().take_while(|c| ok(*c)).map(char::len_utf8).sum::<usize>();
        let t = if c.is_whitespace() { i += c.len_utf8(); continue }
        else if src[i..].starts_with("--") || src[i..].starts_with("//") { i = run(i, &|c| c != '\n'); continue }
        else if c == '`' {
            let n = src[i..].bytes().take_while(|b| *b == b'`').count();
            // As in Markdown, a longer fence allows shorter ones inside.
            let fence = "`".repeat(n);
            let mut at = i + n;
            let end = loop {
                let Some(p) = src[at..].find(&fence) else { break None };
                let k = src[at + p..].bytes().take_while(|b| *b == b'`').count();
                if k == n { break Some(at + p); }
                at += p + k;
            };
            match end { Some(e) if src[from + n..e].trim().is_empty() => { i = e + n; bad.push(wrong(At { from, to: i }, "there is no code here")); continue } Some(e) => {
                i = e + n;
                let code = src[from + n..e].trim();
                // What people write for "whatever arguments", and for "whatever is in it".
                let ours = code.replace("(...)", "($$$)").replace("($$)", "($$$)");
                let ours = ours.strip_suffix(".*").unwrap_or(&ours);
                if ours != code { old.push(wrong(At { from, to: i }, if code.ends_with(".*") { "leave out `.*`: what is read from it is included" } else { "any arguments are `$$$`" })); }
                T::Code(ours.into())
            } None if src[from + n..].trim().is_empty() && from > 0 => { old.push(wrong(At { from, to: from + n }, "a backtick too many: no code starts here")); break }
            // "`x.close()``", as at the end of an example in a text.
            None if src.trim_end().ends_with("``") && !src[from + n..].trim_end().trim_end_matches('`').contains('`') => {
                old.push(wrong(At { from, to: src.trim_end().len() }, format!("the code ends with {fence}, as it starts")));
                i = src.len();
                T::Code(src[from + n..].trim_end().trim_end_matches('`').trim().into())
            }
            None => { bad.push(wrong(At { from, to: from + n }, format!("the code that starts here never ends; close it with {fence}"))); break }
            }
        } else if c == '"' || c == '\'' {
            let (mut s, mut at, mut done) = (String::new(), i + 1, false);
            while let Some(x) = src[at..].chars().next() {
                at += x.len_utf8();
                if x == c { done = true; break; }
                if x == '\\' && let Some(y) = src[at..].chars().next().filter(|y| *y == c || *y == '\\') { s.push(y); at += y.len_utf8(); } else { s.push(x); }
            }
            i = at;
            if !done { bad.push(wrong(At { from, to: from + 1 }, "this quotation never ends")); break }
            T::Text(s)
        } else if c.is_ascii_digit() || (c == '.' && b.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            let d = |r: std::ops::Range<usize>| src.get(r).is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()));
            if d(i..i + 4) && src.get(i + 4..i + 5) == Some("-") && d(i + 5..i + 7) && src.get(i + 7..i + 8) == Some("-") && d(i + 8..i + 10) { i += 10; T::Date(src[from..i].into()) } else {
                i = run(i, &|c| c.is_ascii_digit() || c == '_');
                let mut decimal = false;
                if b.get(i) == Some(&b'.') && b.get(i + 1).is_some_and(u8::is_ascii_digit) {
                    decimal = true;
                    i = run(i + 1, &|c| c.is_ascii_digit() || c == '_');
                }
                if matches!(b.get(i), Some(b'e' | b'E')) {
                    let start = i + 1 + usize::from(matches!(b.get(i + 1), Some(b'+' | b'-')));
                    if b.get(start).is_some_and(u8::is_ascii_digit) {
                        decimal = true;
                        i = run(start, &|c| c.is_ascii_digit() || c == '_');
                    }
                }
                let text = src[from..i].replace('_', "");
                let token = if decimal {
                    text.parse().ok().and_then(Real::new).map(T::Real)
                } else if text == "9223372036854775808" && matches!(out.last(), Some((T::Sign("-"), _))) {
                    // Only the negative literal fits in i64.
                    Some(T::MinMagnitude)
                } else {
                    text.parse().ok().map(T::Number)
                };
                let Some(token) = token else { bad.push(wrong(At { from, to: i }, "this number is too large")); continue };
                token
            }
        } else if c.is_alphabetic() || c == '_' { i = run(i, &|c| c.is_alphanumeric() || c == '_'); T::Word(src[from..i].into()) }
        else if c == '$' { i = run(i + 1, &|c| c.is_alphanumeric() || c == '_' || c == '$'); T::Hole(src[from + 1..i].into()) }
        else if let Some(s) = ["==", "!=", "<>", ">=", "<=", "(", ")", ",", ".", "=", "<", ">", "*", "/", "~", "-", "+", "^", "@", "{", "}", ":", ";"].into_iter().find(|s| src[i..].starts_with(s)) { i += s.len(); let is = match s { "==" => "=", "<>" => "!=", s => s }; if is != s { old.push(wrong(At { from, to: i }, format!("this is `{is}` here"))); } T::Sign(is) }
        else { i += c.len_utf8(); bad.push(wrong(At { from, to: i }, format!("`{c}` means nothing here"))); continue };
        out.push((t, At { from, to: i }));
    }
    out.push((T::End, At { from: src.trim_end().len(), to: src.trim_end().len() }));
    (out, bad, old)
}

const CLAUSES: &[&str] = &["define", "find", "where", "group", "having", "sort", "order", "limit", "show", "at", "new", "gone"];
/// Words of the grammar, which cannot be names.
pub(crate) const GRAMMAR: &[&str] = &["derive", "define", "find", "where", "group", "having", "sort", "order", "limit", "show", "at", "new", "gone", "and", "or", "except", "not", "of", "in", "inside", "has", "some", "no", "every", "all", "count", "sum", "max", "like", "since", "by", "it", "is", "from", "to", "through", "avoiding", "path", "paths", "that", "which", "with", "contains", "asc", "desc", "up", "down", "nothing"];
const FOREIGN: &[&str] = &["select", "return", "match", "list", "get"];
/// Deeper nesting than anyone writes; stops the machine's stack from ending.
pub(crate) const DEEP: Limit = Limit::new("query_nesting", 60, "Levels of ( ), `not` and sets within sets in a query.").within(1, 200);

struct Parser<'a> { bindings:Vec<(S,Option<String>)>, src: &'a str, w: &'a Words, t: Vec<(T, At)>, i: usize, names: Vec<String>, deep: u32, /// Too deep already, whatever else the words could mean.
    sunk: bool,
    /// What is named where we are: the things of a row, then one more level
    /// for each ( ) around us.
    scope: Vec<Vec<String>>,
    /// The code that has a name, so that `$X of NAME` is a part of it.
    coded: Vec<(String, S)>,
    /// Conditions that were not written after `where`.
    early: Vec<C>,
    /// What was said in other words than ours, and sets made of such words,
    /// by where they are.
    old: Vec<Problem>, made: Vec<(usize, usize)>,
    /// Words of this query, so that a name we choose is a new one.
    used: Vec<String>,
    /// Is a path what it finds? Then `path` is that.
    route: bool }

/// Every mistake found, or the query.
pub fn parse(src: &str, w: &Words) -> Result<Query, Vec<Problem>> {
    let (q, mut old) = understand(src, w)?;
    if old.is_empty() { return Ok(q); }
    old.truncate(4);
    if let Some(l) = old.last_mut() { l.instead = Some(q.to_string()); }
    Err(old)
}
/// The query, and what in it must be said in another way.
pub fn understand(src: &str, w: &Words) -> Result<(Query, Vec<Problem>), Vec<Problem>> {
    let (t, mut bad, old) = lex(src);
    // Of a query in another language, say that rather than what is odd in it.
    let foreign = matches!(t.first(), Some((T::Word(w), _)) if FOREIGN.contains(&w.to_lowercase().as_str()));
    if !bad.is_empty() && !foreign { return Err(bad); }
    bad.clear();
    let used = t.iter().filter_map(|t| if let T::Word(w) = &t.0 { Some(w.clone()) } else { None }).collect();
    let mut p = Parser { bindings:vec![],src, w, t, i: 0, names: vec![], deep: 0, sunk: false, scope: vec![vec![]], coded: vec![], early: vec![], old, made: vec![], used, route: false };
    let mut q = Query::default();
    while p.peek() != &T::End {
        let (from, known, keep) = (p.i, p.names.len(), p.is("find") || p.is("define"));
        if let Err(e) = p.clause(&mut q) {
            if !keep { p.names.truncate(known); }
            bad.push(e);
            if foreign { break; }
            p.deep = 0;
            p.sunk = false;
            p.scope.truncate(1);
            // Go on with the next clause: one mistake must not hide another.
            if p.i == from { p.i += 1; }
            while p.peek() != &T::End && !(p.starts_clause() && p.first_on_line()) { p.i += 1; }
        }
    }
    if q.find.is_empty() && bad.is_empty() { bad.push(wrong(p.here(), "there is nothing to find").or("find functions f")); }
    if !bad.is_empty() { return Err(bad); }
    let all = std::mem::take(&mut p.early).into_iter().chain(q.keep.take()).collect();
    q.keep = p.joined(all);
    for (binding,_) in &p.bindings {
        if !q.keep.as_ref().is_some_and(|c|bindings::required(c,binding.at)){return Err(vec![wrong(binding.at,"an assertion binding must be a positive conjunct of the outer filter")]);}
    }
    q.find.splice(0..0,p.bindings.drain(..));
    let is = |e: &E, n: &str| matches!(&e.x, ExprX::Set(S { x: SetX::Word(w), .. }) if w == n);
    if !q.group.is_empty() && q.find.iter().all(|(_, n)| n.as_ref().is_some_and(|n| q.group.iter().any(|e| is(e, n)))) {
        p.old.push(wrong(q.group[0].at, "each of these is a row already; leave out `group by`"));
        q.group.clear();
        q.show.retain(|e| e.x != ExprX::Count(None));
        q.sort.retain(|e| e.0.x != ExprX::Count(None));
        // What was asked of the group is asked of the row.
        if let Some(h) = q.having.take() && !matches!(&h.x, CondX::Compare(E { x: ExprX::Count(None), .. }, ..)) { q.keep = p.joined(q.keep.take().into_iter().chain([h]).collect()); }
    }
    let mut old = p.old;
    // Who gives a name will use it.
    if old.iter().any(|o| o.say.starts_with(NAME)) { old.retain(|o| o.say != MINE); }
    let mut seen = vec![];
    old.retain(|o| { let new = !seen.contains(&o.say); seen.push(o.say.clone()); new });
    old.sort_by_key(|o| o.at.from);
    Ok((q, old))
}
const NAME: &str = "give each of these a name, and speak of it by that:";
const MINE: &str = "say of which thing, by its name";
fn word(at: At, w: &str) -> S { S { at, x: SetX::Word(w.into()) } }
/// Call the thing `from` by another name in this condition.
fn rename(s: &mut S, from: &str, to: &str) { if let SetX::Word(w) = &mut s.x && w == from { *w = to.into(); } }
type Item = (S, Option<String>, Option<C>);

impl Parser<'_> {
    fn peek(&self) -> &T { &self.t[self.i.min(self.t.len() - 1)].0 }
    fn after(&self, n: usize) -> &T { &self.t[(self.i + n).min(self.t.len() - 1)].0 }
    fn here(&self) -> At { self.t[self.i.min(self.t.len() - 1)].1 }
    fn last(&self) -> At { self.t[self.i.saturating_sub(1).min(self.t.len() - 1)].1 }
    fn next(&mut self) { self.i += 1; }
    fn is(&self, w: &str) -> bool { matches!(self.peek(), T::Word(x) if x == w) }
    fn eat(&mut self, w: &str) -> bool { let y = self.is(w); if y { self.next(); } y }
    fn sign(&mut self, s: &str) -> bool { let y = matches!(self.peek(), T::Sign(x) if *x == s); if y { self.next(); } y }
    fn text(&self, a: At) -> &str { &self.src[a.from..a.to] }
    fn first_on_line(&self) -> bool { let a = self.here().from; self.src[..a].trim_end_matches([' ', '\t']).chars().next_back().is_none_or(|c| c == '\n') }
    fn starts_clause(&self) -> bool { matches!(self.peek(), T::Word(w) if CLAUSES.contains(&w.as_str())) }
    /// The next few words, to compare with phrases.
    fn words_at(&self, n: usize) -> Vec<&str> { (n..n + 3).map_while(|n| if let T::Word(w) = self.after(n) { Some(w.as_str()) } else { None }).collect() }
    fn words(&self) -> Vec<&str> { self.words_at(0) }
    fn expected(&self, what: &str) -> Problem {
        let at = self.here();
        match self.peek() { T::End => wrong(at, format!("the query ends here, but {what} should follow")), _ => wrong(at, format!("expected {what}, not `{}`", self.text(at))) }
    }
    fn need(&mut self, s: &str, why: &str) -> P<()> { if self.sign(s) { Ok(()) } else { Err(self.expected(&format!("`{s}` {why}"))) } }

    // Other ways to say things.

    /// This has another form, which the whole query will show.
    fn old(&mut self, at: At, say: impl Into<String>) { self.old.push(wrong(at, say)); }
    /// One word that has a better one.
    fn better(&mut self, at: At, w: &str) { if self.text(at) != w { let say = format!("the word is `{w}`"); self.old(at, say); } }
    fn known(&self, w: &str) -> bool { self.names.iter().any(|n| n == w) }
    /// A name that nothing has yet, for one of these.
    fn letter(&mut self, kind: &S) -> String {
        let first = if let SetX::Word(w) = &kind.x { w.get(..1).unwrap_or("x") } else { "x" };
        let n = [first, "g", "h", "k", "m", "n", "p", "u", "v", "w", "y", "z"].into_iter().find(|n| *n != "a" && !self.used.iter().any(|u| u == n)).map_or_else(|| format!("x{}", self.used.len()), String::from);
        self.used.push(n.clone());
        n
    }
    fn joined(&self, v: Vec<C>) -> Option<C> {
        let mut out: Vec<C> = vec![];
        for c in v { if let CondX::And(x) = c.x { out.extend(x); } else { out.push(c); } }
        if out.len() < 2 { return out.pop(); }
        Some(C { at: out[0].at.to(out[out.len() - 1].at), x: CondX::And(out) })
    }
    /// The thing that a condition is about if it does not say.
    fn me(&mut self, at: At) -> P<S> {
        let here = self.scope.iter().rev().find(|s| !s.is_empty()).cloned().unwrap_or_default();
        match &here[..] {
            // What a path ends at can have a name, and few think of giving it one.
            [] if self.src[..at.from].contains(" path from ") => {
                let before = self.src[..at.from].trim_end();
                let before = before.strip_suffix("where").unwrap_or(before).trim_end();
                Err(wrong(at, "name what the path ends at, and speak of it by that name").or(format!("{before} x where x.function {}", match self.text(at) { "changed" | "added" => self.rest(), _ => "…" })))
            }
            [] => Err(wrong(at, "say of what").or("find functions f where f.lines > 50")),
            [x] => Ok(word(at, x)),
            more => Err(wrong(at, format!("a row has several things; say which this is about: {}", more.join(" or "))).or(format!("{}{}{}", more[0], if self.w.prop(self.text(at)).is_some() { "." } else { " " }, self.text(at)))),
        }
    }
    fn mine(&mut self, at: At) -> P<S> { let s = self.me(at)?; self.old(at, MINE); Ok(s) }
    /// A set that was named by a relation: those of a kind that stand in one.
    fn made(&mut self, at: At, kind: &str, is: impl FnOnce(S) -> CondX) -> S {
        let set = word(at, kind);
        let g = self.letter(&set);
        self.made.push((at.from, at.to));
        let cond = C { at, x: is(word(at, &g)) };
        S { at, x: SetX::Where { set: set.into(), name: Some(g), cond: Some(cond.into()) } }
    }
    fn related(&mut self, from: At, w: &str, was: Was, many: bool, of: S) -> P<S> {
        let at = from.to(of.at);
        let verb = |v: &str| How::Verb(v.trim_end_matches('+').into(), many || v.ends_with('+'));
        if !matches!(was, Was::Say(_)) { self.old(from, format!("`{w} of` is said with {}", match was { Was::Doer(k, v) => format!("a verb: {k} g where g {v} …"), Was::Done(k, v) => format!("a verb: {k} g where … {v} g"), Was::Inner(k) => format!("`in`: {k} g where g in …"), Was::Outer(k) => format!("`in`: {k} g where … in g"), _ => String::new() })); }
        // `file of callers of f`: the files that call it.
        if was == Was::Outer("files") && self.made.contains(&(of.at.from, of.at.to)) && let SetX::Where { set, name: Some(n), cond: Some(c) } = &of.x && let CondX::Is(a, h @ How::Verb(..), b) = &c.x && **set == word(set.at, "anything") && *a == word(a.at, n) {
            let (h, b) = (h.clone(), b.clone());
            return Ok(self.made(at, "files", |g| CondX::Is(g, h, b)));
        }
        Ok(match was {
            Was::Doer(k, v) => self.made(at, k, |g| CondX::Is(g, verb(v), of)),
            Was::Done(k, v) => self.made(at, k, |g| CondX::Is(of, verb(v), g)),
            // What stands around some code, or what is in it?
            Was::Inner(k) if !matches!(of.x, SetX::Code(_) | SetX::Part(..)) => self.made(at, k, |g| CondX::Is(g, How::In, of)),
            Was::Inner(k) | Was::Outer(k) => self.made(at, k, |g| CondX::Is(of, How::In, g)),
            Was::Say(s) => return Err(wrong(from, format!("there is no `{w} of`")).or(s)),
            Was::Passive(_) | Was::Active(_) => return Err(wrong(from, format!("there is no `{w} of`"))),
        })
    }
    /// A noun of old: its place among the words is that of a set.
    fn noun(&self, w: &str) -> Option<Was> { self.w.was(&[w]).map(|x| x.0).filter(|x| !matches!(x, Was::Passive(_) | Was::Active(_))) }
    /// Take back what `made` made, for its parts to be used further out.
    fn unmade(&mut self, s: S) -> Item {
        if self.made.contains(&(s.at.from, s.at.to)) && let SetX::Where { set, name, cond } = s.x { return (*set, name, cond.map(|c| *c)); }
        (s, None, None)
    }
    /// Is there one of these, or none?
    fn exists(&mut self, at: At, yes: bool, s: S) -> C {
        let (set, name, cond) = self.unmade(s);
        // `no callers of f` is `nothing calls f`.
        if let (SetX::Word(k), Some(g), Some(C { x: CondX::Is(a, how @ How::Verb(..), b), .. })) = (&set.x, &name, &cond) {
            let is = |s: &S| matches!(&s.x, SetX::Word(w) if w == g);
            let any = |s: &S| word(s.at, "anything");
            let x = if is(a) && k == "anything" { Some((any(a), b.clone())) } else if is(b) && !matches!(a.x, SetX::Or(_)) { Some((a.clone(), any(b))) } else { None };
            if let Some((a, b)) = x { let c = C { at, x: CondX::Is(a, how.clone(), b) }; return if yes { c } else { denied(at, c) }; }
        }
        let s = if cond.is_some() { S { at, x: SetX::Where { set: set.into(), name, cond: cond.map(Box::new) } } } else { set };
        let e = |x| E { at, x };
        C { at, x: CondX::Compare(e(ExprX::Count(Some(s))), if yes { Op::Gt } else { Op::Eq }, e(ExprX::Number(0))) }
    }

    fn clause(&mut self, q: &mut Query) -> P<()> {
        let at = self.here();
        let T::Word(w) = self.peek().clone() else { return Err(self.expected("`find`, or another clause")) };
        if q.find.is_empty() && CLAUSES.contains(&w.as_str()) && !matches!(w.as_str(), "define" | "find") { return Err(wrong(at, format!("`{w}` comes after `find`"))); }
        self.next();
        let mut short = false;
        let twice = |there: bool| if there { Err(wrong(at, format!("there are two `{w}` clauses")).or(if w == "where" { "join them with `and`".to_string() } else { format!("keep one `{w}`") })) } else { Ok(()) };
        match w.as_str() {
            "define" => {
                let name = self.name("a name for the definition")?;
                if !self.sign("=") { return Err(self.expected(&format!("`=` after `define {name}`"))); }
                self.names.push(name.clone());
                let s = self.narrowed()?;
                q.define.push((name, s, at));
            }
            "find" => {
                twice(!q.find.is_empty())?;
                loop {
                    // `functions f, g` are two functions.
                    let more = match (q.find.last(), self.peek()) { (Some((S { x: SetX::Word(k), .. }, _)), T::Word(n)) if self.w.kind(n).is_none() && !self.known(n) && !GRAMMAR.contains(&n.as_str()) && !matches!(self.after(1), T::Word(x) if x == "of") => Some(k.clone()), _ => None };
                    let (set, name, cond) = if let Some(k) = more { let at = self.here(); (word(at, &k), self.maybe_name()?, None) } else { self.item()? };
                    let path = matches!(set.x, SetX::Path { .. });
                    self.route |= path;
                    let name = match name { None if !path => { let n = self.letter(&set); self.old(set.at, format!("{NAME} {k} {n}", k = self.text(set.at))); self.names.push(n.clone()); Some(n) } n => n };
                    self.scope[0].extend(name.clone());
                    self.early.extend(cond);
                    q.find.push((set, name));
                    if !self.sign(",") { break; }
                }
                // `where` may have been left out if what follows can only be one.
                if self.condition_follows() { short = true; self.old(self.here(), "`where` comes before a condition"); let c = self.cond()?; self.early.push(c); }
            }
            "where" => { twice(q.keep.is_some())?; q.keep = Some(self.cond()?); }
            "group" => { twice(!q.group.is_empty())?; if !self.eat("by") { self.old(at, "this is `group by`"); } q.group = self.list(Self::expr)?; if self.eat("having") { q.having = Some(self.cond()?); } }
            "having" => { twice(q.having.is_some())?; q.having = Some(self.cond()?); }
            "sort" | "order" => {
                twice(!q.sort.is_empty())?;
                if !self.eat("by") || w == "order" { self.old(at, "this is `sort by`"); }
                q.sort = self.list(|p| {
                    let e = p.expr()?;
                    let at = p.here();
                    let up = p.eat("asc");
                    if !up && !p.eat("desc") { for (w, up) in [("up", true), ("ascending", true), ("down", false), ("descending", false)] { if p.eat(w) { p.old(at, "the greatest comes first, unless you say `asc`"); return Ok((e, !up)); } } }
                    Ok((e, !up))
                })?;
            }
            "limit" => { twice(q.limit.is_some())?; let T::Number(n) = self.peek().clone() else { return Err(self.expected("a number")) }; self.next(); q.limit = Some(n as u64); }
            "show" => { twice(!q.show.is_empty())?; q.show = self.list(Self::expr)?; }
            "at" => { twice(q.at.is_some())?; q.at = Some(self.rev()?); }
            "new" | "gone" => {
                if !self.eat("since") { return Err(self.expected(&format!("`since` after `{w}`"))); }
                let r = Some(self.rev()?);
                let to = if w == "new" { &mut q.new } else { &mut q.gone };
                twice(to.is_some())?;
                *to = r;
            }
            _ => {
                let p = wrong(at, format!("a query has no `{w}` clause"));
                return Err(match w.to_lowercase().as_str() {
                    x if FOREIGN.contains(&x) => p.or(if w.eq_ignore_ascii_case("return") { "show f.name, …" } else { "find functions f, then `where` and `show`" }),
                    x => match nearest(x, CLAUSES.iter().copied()) { Some(c) => p.or(format!("{c} …")), None if (self.w.is_word(x) || self.noun(x).is_some()) && q.find.is_empty() => p.or("find functions f where …"), None => p },
                });
            }
        }
        match self.peek() {
            T::End => Ok(()),
            // A guess here would quietly answer another question.
            T::Word(x) if x == "at" && w != "at" && (q.keep.is_some() || short) && !self.first_on_line() => {
                let at = self.here();
                self.next();
                let r = rev(&self.rev()?);
                Err(wrong(at, format!("is `at {r}` meant for this condition, or for the whole query?")).or(format!("`at {r}` right after `find …`, or on its own line, for the whole query;   `… gone since {r}` at the end for what held then and no longer does")))
            }
            _ if self.starts_clause() || self.is("define") => Ok(()),
            T::Word(x) if matches!(x.as_str(), "and" | "or" | "except") => Err(wrong(self.here(), format!("`{x}` cannot follow here"))),
            // `c in functions f where …`
            T::Word(n) if !GRAMMAR.contains(&n.as_str()) && self.w.kind(self.text(self.last())).is_some() => { let e = wrong(self.here(), "a set with a condition stands in ( )"); Err(e.or(format!("({} {n} where …)", self.text(self.last())))) }
            _ => Err(self.expected("the next clause")),
        }
    }
    fn list<X>(&mut self, mut one: impl FnMut(&mut Self) -> P<X>) -> P<Vec<X>> { let mut v = vec![one(self)?]; while self.sign(",") { v.push(one(self)?); } Ok(v) }
    fn name(&mut self, what: &str) -> P<String> {
        let at = self.here();
        let T::Word(w) = self.peek().clone() else { return Err(self.expected(what)) };
        if GRAMMAR.contains(&w.as_str()) || self.w.is_word(&w) { return Err(wrong(at, format!("`{w}` already is a word of the language and cannot be a name")).or(format!("my_{w}"))); }
        if self.known(&w) { return Err(wrong(at, format!("`{w}` already names something in this query"))); }
        self.next();
        Ok(w)
    }
    fn maybe_name(&mut self) -> P<Option<String>> {
        match self.peek() {
            T::Word(w) if !GRAMMAR.contains(&w.as_str()) && !self.w.is_word(w) && self.w.verb(&self.words()).is_none() && self.w.since(&self.words()).is_none() && self.w.was(&self.words()).is_none() => {
                // `find functions wher f.exported` must not name them "wher".
                if w.len() > 3 && let Some(c) = nearest(w, CLAUSES.iter().copied()) { return Err(wrong(self.here(), format!("this would name them `{w}`; is it meant to be `{c}`?")).or(c)); }
                let n = self.name("a name")?;
                self.names.push(n.clone());
                Ok(Some(n))
            }
            _ => Ok(None),
        }
    }
    /// A revision is a text in quotes, or was once anything up to a space.
    fn rev(&mut self) -> P<String> {
        let at = self.here();
        let s = match self.peek().clone() {
            T::End => return Err(self.expected("a branch, tag, commit or date")),
            T::Text(s) => { self.next(); s }
            T::Number(_) if self.ago() => { let s = self.old_time()?; self.old(at, format!("put this in quotes: \"{s}\"")); s }
            _ => {
                let end = self.src[at.from..].find(|c: char| c.is_whitespace() || matches!(c, ')' | ',')).map_or(self.src.len(), |n| at.from + n);
                while self.peek() != &T::End && self.here().from < end { self.next(); }
                let s: String = self.src[at.from..end].into();
                self.old(at, format!("put a version in quotes: \"{s}\""));
                s
            }
        };
        if s.is_empty() || s.starts_with('-') || s.contains(['\n', '`', '"', '\\']) { return Err(wrong(at, "this is not a revision")); }
        Ok(s)
    }
    fn ago(&self) -> bool { matches!(self.after(1), T::Word(w) if matches!(w.as_str(), "day" | "days" | "week" | "weeks" | "month" | "months" | "year" | "years")) }
    fn old_time(&mut self) -> P<String> {
        let at = self.here();
        self.next(); self.next();
        if !self.eat("ago") { return Err(self.expected("`ago`")); }
        Ok(self.text(at.to(self.last())).split_whitespace().collect::<Vec<_>>().join(" "))
    }

    // Sets.

    /// What stands in ( ), after `not` or after a verb is one level each.
    fn deeper<X>(&mut self, f: impl FnOnce(&mut Self) -> P<X>) -> P<X> {
        // One more, for the name that stands innermost.
        if self.deep as u64 > self.w.limits.of(&DEEP) { self.sunk = true; return Err(wrong(self.here(), "this is nested too deeply; use `define`")); }
        self.deep += 1;
        let r = f(self);
        self.deep -= 1;
        r
    }
    /// Several sets joined by `or`, or a single one. `and` and `except` were
    /// conditions on what is found.
    fn set(&mut self) -> P<S> {
        let first = self.primary()?;
        let mix = |p: &Self| match p.peek() { T::Word(w) if matches!(w.as_str(), "and" | "or" | "except") => Some(w.clone()), _ => None };
        let Some(m) = mix(self) else { return Ok(first) };
        let mut v = vec![first];
        while let Some(x) = mix(self) {
            let at = self.here();
            if x != m {
                let (a, all) = (v[0].at.to(v[v.len() - 1].at), v[v.len() - 1].at);
                self.next();
                let next = self.primary().map(|s| self.text(s.at).to_string()).unwrap_or("…".into());
                let head = &self.src[a.from..all.from];
                return Err(wrong(at, format!("`{m}` and `{x}` together need ( ) to be clear")).or(format!("({}) {x} {next}   or   {head}({} {x} {next})", self.text(a), self.text(all))));
            }
            self.next();
            v.push(self.primary()?);
        }
        let at = v[0].at.to(v[v.len() - 1].at);
        if m == "or" { return Ok(S { at, x: SetX::Or(v) }); }
        self.old(at, format!("sets are joined only by `or`; say the rest after `where`: … where f {}in …", if m == "and" { "" } else { "not " }.trim_start()).replace("f not in", "not f in"));
        let mut v = v.into_iter();
        let (set, name, first) = { let s = v.next().unwrap(); self.unmade(s) };
        let name = name.unwrap_or_else(|| self.letter(&set));
        let mut all: Vec<C> = first.into_iter().collect();
        for s in v {
            let whole = s.at;
            let (k, n, c) = self.unmade(s);
            let c = match (n, c) {
                // `callers of f and callers of g`: both are said of the same.
                (Some(n), Some(mut c)) if k.x == set.x || matches!(&k.x, SetX::Word(k) if k == "anything") => { renamed(&mut c, &n, &name); c }
                (n, c) => {
                    let one = matches!(&k.x, SetX::Word(w) if self.known(w));
                    let s = if c.is_some() { S { at: whole, x: SetX::Where { set: k.into(), name: n, cond: c.map(Box::new) } } } else { k };
                    C { at: whole, x: CondX::Is(word(at, &name), if one { How::Same } else { How::In }, s) }
                }
            };
            all.push(if m == "and" { c } else { denied(whole, c) });
        }
        self.made.push((at.from, at.to));
        Ok(S { at, x: SetX::Where { set: set.into(), name: Some(name), cond: self.joined(all).map(Box::new) } })
    }
    /// `SET [NAME]`, and what words of old said of it.
    fn item(&mut self) -> P<Item> {
        // `callers c of f` was `callers of f c`.
        let early = matches!((self.peek(), self.after(1), self.after(2)), (T::Word(n), T::Word(x), T::Word(of)) if of == "of" && self.noun(n).is_some() && !GRAMMAR.contains(&x.as_str()) && !self.w.is_word(x));
        let moved = early.then(|| self.t.remove(self.i + 1).0);
        let set = self.set();
        if let Some(t) = moved { let at = self.last(); self.t.insert(self.i, (t, at)); }
        let (set, mut name, mut cond) = { let s = set?; self.unmade(s) };
        // `functions "save"`, and with a path the path alone.
        if let (SetX::Word(k), T::Text(s), None) = (&set.x, self.peek().clone(), &cond) && self.w.kind(k).is_some() {
            let at = self.here();
            self.next();
            let g = self.letter(&set);
            let path = self.w.is_path(&s);
            self.old(at, if path { "a path is compared, or stands alone where a set is needed" } else { "a name is compared" });
            let of = word(at, &g);
            cond = Some(C { at, x: CondX::Compare(E { at, x: ExprX::Prop { of, word: if path { "path" } else { "name" }.into(), rev: None } }, Op::Eq, E { at, x: ExprX::Text(s) }) });
            name = Some(g);
        }
        if let Some(n) = self.maybe_name()? {
            if let (Some(g), Some(c)) = (&name, &mut cond) { renamed(c, g, &n); }
            name = Some(n);
        } else if let Some(n) = &name { self.names.push(n.clone()); }
        if let (Some(n), SetX::Code(_)) = (&name, &set.x) { self.coded.push((n.clone(), set.clone())); }
        Ok((set, name, cond))
    }
    /// `SET [NAME where CONDITION]`.
    fn narrowed(&mut self) -> P<S> {
        let from = self.here();
        let known = self.names.len();
        let (set, mut name, first) = self.item()?;
        let mut all: Vec<C> = first.into_iter().collect();
        let at = self.here();
        let clause = self.eat("where");
        if clause || self.eat("that") || self.eat("which") || self.eat("with") || self.condition_follows() {
            if !clause { self.old(at, "`where` comes before a condition"); }
            let n = match &name { Some(n) => n.clone(), None => { let n = self.letter(&set); self.old(set.at, format!("{NAME} {k} {n}", k = self.text(set.at))); self.names.push(n.clone()); n } };
            name = Some(n.clone());
            self.scope.push(vec![n]);
            let c = self.cond();
            self.scope.pop();
            all.push(c?);
        }
        self.names.truncate(known);
        // A name that nothing uses is no part of the set.
        let Some(cond) = self.joined(all) else { return Ok(set) };
        Ok(S { at: from.to(self.last()), x: SetX::Where { set: set.into(), name, cond: Some(cond.into()) } })
    }
    /// Does another way to say a verb stand here?
    fn said_before(&self, n: usize) -> bool { match self.w.was(&self.words_at(n)) { Some((Was::Passive(_) | Was::Active(_), _)) => true, Some((Was::Say(_), l)) => l > 1 || matches!(self.after(n + 1), T::Text(_)), _ => false } }
    fn condition_follows(&self) -> bool {
        match self.peek() {
            T::Word(w) => matches!(w.as_str(), "in" | "inside" | "has" | "not" | "is" | "are" | "some" | "no" | "every" | "count" | "that" | "which" | "with" | "nothing") || self.w.verb(&self.words()).is_some() || self.w.since(&self.words()).is_some() || self.w.prop(w).is_some() || self.said_before(0),
            _ => false,
        }
    }
    fn along(&self, n: usize) -> Option<(Along, usize)> {
        let w = |n| if let T::Word(w) = self.after(n) { w.as_str() } else { "" };
        let path = |n| matches!(w(n), "path" | "paths");
        match w(n) { "call" | "execution" | "data" if path(n + 1) => Some((match w(n) { "call" => Along::Calls, "execution" => Along::Execution, _ => Along::Data }, 2)), "path" | "paths" if matches!(w(n + 1), "from" | "to") => Some((Along::Execution, 1)), "flow" | "flows" if w(n + 1) == "from" => Some((Along::Data, 1)), _ => None }
    }
    /// `call path from A to B [avoiding C]`.
    fn path(&mut self, along: Along, n: usize) -> P<(Along, S, S)> {
        let from = self.here();
        self.i += n;
        let at = from.to(self.last());
        if self.text(at).split_whitespace().ne([along.word(), "path"]) { self.old(at, format!("the words are `{} path`", along.word())); }
        let a = if self.eat("from") { self.place()? } else if self.is("to") { self.mine(at)? } else { return Err(self.expected("`from`, and where the path starts")) };
        if self.peek() == &T::Sign(".") { return Err(wrong(self.here(), "a path starts at a thing, and not at something said of it; the beginning of its function is `entry`").or(format!("{} path from entry to …", along.word()))); }
        if !self.eat("to") { return Err(self.expected("`to`, and where the path ends")); }
        Ok((along, a, self.place()?))
    }
    fn avoiding(&mut self) -> P<Option<S>> {
        let at = self.here();
        if self.is("except") && matches!(self.after(1), T::Word(w) if w == "through") { self.next(); self.next(); self.old(at.to(self.last()), "the word is `avoiding`"); } else if self.eat("avoids") { self.old(at, "the word is `avoiding`"); } else if !self.eat("avoiding") { return Ok(None); }
        let s = self.place()?;
        if matches!(self.peek(), T::Sign(",")) { return Err(wrong(self.here(), "what a path avoids is one set; join several with `or`")); }
        Ok(Some(s))
    }
    fn primary(&mut self) -> P<S> { self.deeper(Self::primary_) }
    fn primary_(&mut self) -> P<S> {
        let from = self.here();
        if let Some((along, n)) = self.along(0) {
            let (along, a, b) = self.path(along, n)?;
            let avoid = self.avoiding()?.map(Box::new);
            return Ok(S { at: from.to(self.last()), x: SetX::Path { along, from: a.into(), to: b.into(), avoid } });
        }
        let x = match self.peek().clone() {
            T::Sign("(") => {
                self.next();
                let mut s = self.narrowed()?;
                if !self.sign(")") {
                    if matches!(self.peek(), T::Word(w) if w == "and" || w == "or") { return Err(wrong(self.here(), "this cannot be joined here; put the part before it in ( )")); }
                    // `(functions g where not g.is_test calls f)`
                    if self.w.verb(&self.words()).is_some() { let set = &self.src[from.from..self.last().to]; return Err(wrong(self.here(), "the ( ) of a set end before the verb").or(format!("{set}) {} …", self.text(self.here())))); }
                    return Err(self.expected("`)`"));
                }
                let whole = from.to(self.last());
                if self.made.contains(&(s.at.from, s.at.to)) { self.made.push((whole.from, whole.to)); }
                s.at = whole;
                return self.dots(s);
            }
            T::Text(s) => { self.next(); SetX::Text(s) }
            T::Code(s) => {
                self.next();
                // `at $X` was once written after the code, or in it.
                if let Some((code, hole)) = s.rsplit_once(" at $").filter(|(_, h)| !h.is_empty() && h.chars().all(|c| c.is_alphanumeric() || c == '_')) {
                    return Err(wrong(from, format!("`at ${hole}` is inside the code")).or(format!("${hole} of `{}`", code.trim())));
                }
                let code = S { at: from, x: SetX::Code(s) };
                if self.is("at") && let T::Hole(h) = self.after(1).clone() { self.next(); self.next(); self.old(from.to(self.last()), format!("a part of code comes first: `${h} of …`")); return Ok(S { at: from.to(self.last()), x: SetX::Part(h, code.into()) }); }
                return Ok(code);
            }
            T::Hole(h) => {
                self.next();
                if !self.eat("of") { return Err(wrong(from, format!("`${h}` is part of some code; say of which")).or(format!("${h} of `code(${h})`"))); }
                let mut of = self.primary()?;
                if let SetX::Word(n) = &of.x && let Some((_, code)) = self.coded.iter().rev().find(|c| c.0 == *n) { of = code.clone(); }
                if !matches!(of.x, SetX::Code(_)) { return Err(wrong(of.at, format!("`${h} of` needs code: its name, or the code itself in backticks"))); }
                SetX::Part(h, of.into())
            }
            T::Word(w) if w == "all" => {
                self.next();
                if let T::Word(w) = self.peek().clone() && matches!(self.after(1), T::Word(x) if x == "of") && let Some(was) = self.noun(&w) { return self.relation(from, &w, was, true); }
                self.old(from, "leave out `all`");
                return self.primary();
            }
            T::Word(w) if w == "it" => {
                if self.scope.len() > 2 || self.scope.len() > 1 && !self.scope[0].is_empty() { return Err(wrong(from, "inside ( ) `it` could mean the inner or the outer thing; use their names, as in `count(functions g where g calls f and g.lines > f.lines) > 0`")); }
                self.next();
                let s = self.mine(from)?;
                return self.dots(s);
            }
            T::Word(w) if self.known(&w) => { self.next(); return self.dots(word(from, &w)); }
            // `importers of file "a.ts"`.
            T::Word(w) if matches!(self.after(1), T::Text(_)) && (self.w.kind(&w).is_some_and(|k| proper(k.word) != w) || self.w.kind(&w).is_none() && self.noun(&w).is_some()) => { self.next(); self.old(from, format!("leave out `{w}`; a name or path in quotes stands for the thing")); return self.primary(); }
            T::Word(w) => {
                let of = matches!(self.after(1), T::Word(x) if x == "of");
                match (self.noun(&w).filter(|_| of), self.w.kind(&w)) {
                    (Some(was), _) => return self.relation(from, &w, was, false),
                    (None, _) if of => {
                        let e = wrong(from, format!("there is no `{w} of`; what things do to each other is said with a verb"));
                        return Err(match nearest(&w, self.w.was.iter().flat_map(|n| n.0.split('|')).filter(|w| self.noun(w).is_some())) { Some(n) => match self.noun(n) { Some(Was::Doer(k, v)) => e.or(format!("{k} g where g {v} …")), Some(Was::Done(k, v)) => e.or(format!("{k} g where … {v} g")), _ => e }, None => { let mut all: Vec<&str> = self.w.verbs.iter().map(|n| proper(n.word)).collect(); all.sort_unstable(); all.dedup(); Problem { say: format!("{}: {}", e.say, all.join(", ")), ..e } } });
                    }
                    (None, Some(k)) => { let k = proper(k.word); self.next(); self.better(from, k); SetX::Word(k.into()) }
                    (None, None) => {
                        if let Some((_, why)) = self.w.later.iter().find(|l| l.0 == w) { return Err(wrong(from, format!("`{w}` is not available yet: {why}"))); }
                        if w == "nothing" { return Err(wrong(from, "`nothing` stands on one side of a verb").or("nothing calls f")); }
                        // `count(callers)`, `no users`: those of the thing at hand.
                        if let Some(was) = self.noun(&w) { self.next(); let of = self.me(from)?; return self.related(from, &w, was, false, of); }
                        if GRAMMAR.contains(&w.as_str()) { return Err(self.expected("a set, such as `functions`")); }
                        if matches!(w.as_str(), "code" | "statements" | "expressions") { return Err(wrong(from, "code is written as an example, in backticks").or("find `JSON.parse($$$)` x")); }
                        if w == "now" { return Err(wrong(from, "a time that is so long ago is text").or("\"90 days ago\"")); }
                        if matches!(self.after(1), T::Sign(".")) && matches!(self.after(2), T::Word(p) if p == "parameters") { return Err(wrong(from, format!("nothing is called `{w}` here; say which parameters")).or("(parameters p where p.function.exported)")); }
                        let e = wrong(from, format!("nothing is called `{w}`"));
                        return Err(match nearest(&w, self.w.kinds.iter().flat_map(|k| k.word.split('|')).chain(self.names.iter().map(String::as_str))) { Some(n) => e.or(self.w.right(n)), None => { let mut all: Vec<&str> = vec![]; for k in &self.w.kinds { let k = proper(k.word); if !all.contains(&k) { all.push(k); } } wrong(from, format!("nothing is called `{w}`; there are {}", all.join(", "))).or(format!("\"{w}\" for a symbol or file of this name")) } });
                    }
                }
            }
            _ => return Err(self.expected("a set: a kind such as `functions`, \"name\", `code`, or ( )")),
        };
        self.dots(S { at: from.to(self.last()), x })
    }
    /// `callers of X`, from its first word on.
    fn relation(&mut self, from: At, w: &str, was: Was, many: bool) -> P<S> {
        self.next(); self.next();
        let of = self.primary()?;
        // `callers of functions in "src"`: which of the two is in there?
        if matches!(&of.x, SetX::Word(w) if self.w.kind(w).is_some()) && self.condition_follows() {
            let (whole, inner) = (self.text(from.to(of.at)), self.text(of.at));
            return Err(wrong(self.here(), format!("is this said of the {w}, or of the {inner}?")).or(format!("give both a name, as in `anything g where g calls (functions h where h.exported)`, for `{whole}`")));
        }
        self.related(from, w, was, many, of)
    }
    /// `f.imports "a.ts"`: a verb as if it were a property.
    fn dotted_verb(&self) -> bool {
        let Some((_, n)) = self.w.verb(&self.words_at(1)) else { return false };
        let n = n + matches!(self.after(1 + n), T::Sign("+")) as usize;
        match self.after(1 + n) { T::Text(_) | T::Code(_) | T::Hole(_) | T::Sign("(") => true, T::Word(w) => self.known(w) || matches!(w.as_str(), "anything" | "nothing") || self.w.kind(w).is_some(), _ => false }
    }
    /// `f.callers`, unless the word is a property.
    fn dots(&mut self, mut s: S) -> P<S> {
        loop {
            // `x.function.lines`: of the function that it stands in.
            if matches!(self.peek(), T::Sign(".")) && let T::Word(w) = self.after(1).clone() && self.w.around(&w) && matches!(self.after(2), T::Sign(".")) { self.next(); self.next(); s = S { at: s.at.to(self.last()), x: SetX::Around(s.into(), w) }; continue; }
            break;
        }
        if matches!(self.peek(), T::Sign(".")) && self.dotted_verb() { return Ok(s); }
        while matches!(self.peek(), T::Sign(".")) && let T::Word(w) = self.after(1).clone() && self.w.prop(&w).is_none() && self.w.since(&self.words_at(1)).is_none() && let Some(was) = self.noun(&w) {
            self.next(); self.next();
            let many = self.sign("+");
            s = self.related(s.at.to(self.last()), &w, was, many, s)?;
        }
        Ok(s)
    }

    // Conditions.

    fn cond(&mut self) -> P<C> {
        let first = self.atom()?;
        let or = match self.peek() { T::Word(w) if w == "and" => false, T::Word(w) if w == "or" => true, _ => return Ok(first) };
        let mut v = vec![first];
        while self.is("and") || self.is("or") {
            if self.is("or") != or {
                let at = self.here();
                let (all, last) = (v[0].at.to(v[v.len() - 1].at), v[v.len() - 1].at);
                self.next();
                let next = self.atom().map(|c| self.text(c.at).to_string()).unwrap_or("…".into());
                let x = if or { "and" } else { "or" };
                return Err(wrong(at, "`and` and `or` together need ( ) to be clear").or(format!("({}) {x} {next}   or   {}({} {x} {next})", self.text(all), &self.src[all.from..last.from], self.text(last))));
            }
            self.next();
            v.push(self.atom()?);
        }
        let at = v[0].at.to(v[v.len() - 1].at);
        Ok(C { at, x: if or { CondX::Or(v) } else { CondX::And(v) } })
    }
    fn atom(&mut self) -> P<C> { if self.is("not") || matches!(self.peek(), T::Sign("(")) { self.deeper(Self::atom_) } else { self.atom_() } }
    fn atom_(&mut self) -> P<C> {
        let from = self.here();
        if self.eat("not") { let c = self.atom()?; return Ok(denied(from.to(c.at), c)); }
        if let Some((along, n)) = self.along(0) { return self.on_path(from, along, n, true); }
        if let T::Word(w) = self.peek().clone() && matches!(w.as_str(), "some" | "any" | "no" | "every") {
            let path = self.along(1);
            self.next();
            if let Some((along, n)) = path {
                self.old(from, match w.as_str() { "no" => "say `not` and the path", "every" => "say that no path avoids it: `not … path from … to … avoiding …`", _ => "leave this out; that there is a path is the condition" });
                return self.on_path(from, along, n, !matches!(w.as_str(), "no" | "every"));
            }
            if w == "every" { return Err(wrong(from, "say what none of them are").or("count(functions g where g calls f and not g.exported) = 0")); }
            let s = self.primary()?;
            // `no users of it in tests`.
            if !self.is("and") && !self.is("or") && self.condition_follows() || self.is("except") { return Err(wrong(self.here(), format!("this is not joined to `{}`", self.text(s.at))).or(format!("count(… where … and {}) {}", self.rest(), if w == "no" { "= 0" } else { "> 0" }))); }
            self.old(from, if w == "no" { "that there is none is `nothing calls f`, or `count(functions g where …) = 0`" } else { "that there is one is `anything calls f`, or `count(functions g where …) > 0`" });
            let at = from.to(s.at);
            return Ok(self.exists(at, w != "no", s));
        }
        // `nothing calls f` is `not anything calls f`.
        if self.is("nothing") {
            if self.w.verb(&self.words_at(1)).is_none() && !self.w.was(&self.words_at(1)).is_some_and(|w| matches!(w.0, Was::Passive(_) | Was::Active(_))) { self.next(); return Err(self.expected("a verb, as in `nothing calls f`,")); }
            self.next();
            let c = self.said(from, word(from, "anything"))?;
            return Ok(denied(c.at, c));
        }
        if matches!(self.peek(), T::Sign("(")) {
            // Either a condition, or a set about which something is said.
            let back = (self.i, self.names.len(), self.old.len(), self.made.len(), self.used.len(), self.scope.len());
            self.next();
            let one = self.cond().and_then(|c| { self.need(")", "after the condition")?; Ok(c) });
            if self.sunk { return one; }
            let went = self.i;
            if let Ok(c) = &one && !self.predicate_follows() { return Ok(C { at: from.to(self.last()), x: c.x.clone() }); }
            self.i = back.0;
            self.names.truncate(back.1); self.old.truncate(back.2); self.made.truncate(back.3); self.used.truncate(back.4); self.scope.truncate(back.5);
            let two = self.primary().and_then(|s| {
                let ends = match self.peek() { T::End | T::Sign(")" | ",") => true, T::Word(w) => matches!(w.as_str(), "and" | "or") || CLAUSES.contains(&w.as_str()) && !matches!(w.as_str(), "at" | "new" | "gone"), _ => false };
                if ends && matches!(s.x, SetX::Where { .. }) { self.old(s.at, "that there is one is `count(…) > 0`, and that there is none `count(…) = 0`"); return Ok(self.exists(s.at, true, s)); }
                self.said(from, s)
            });
            return match (one, two) { (_, Ok(c)) => Ok(c), (Err(a), Err(b)) => Err(if went > self.i || a.at.from >= b.at.from { a } else { b }), (Ok(_), Err(b)) => Err(b) };
        }
        if self.is("count") || self.is("sum") || self.is("max") || matches!(self.peek(), T::Number(_) | T::Real(_) | T::Date(_)) || matches!((self.peek(), self.after(1)), (T::Text(_), T::Sign("=" | "!=" | "<" | "<=" | ">" | ">="))) { let e = self.expr()?; return self.compared(from, e); }
        let subject = match self.peek() {
            T::Word(w) if w == "it" || self.known(w) => true,
            T::Text(_) | T::Code(_) | T::Hole(_) => true,
            // `tests calls+ f`, but not `calls "save"`.
            T::Word(w) => matches!(self.after(1), T::Word(x) if x == "of") || self.w.kind(w).is_some() && (matches!(self.after(1), T::Word(x) if matches!(x.as_str(), "in" | "inside" | "has")) || self.w.verb(&self.words_at(1)).is_some() || self.said_before(1)),
            _ => false,
        };
        // `complexity of f` is `f.complexity`.
        if let T::Word(w) = self.peek().clone() && matches!(self.after(1), T::Word(x) if x == "of") && self.noun(&w).is_none() && self.w.prop(&w).is_some() { let e = self.expr()?; return self.valued(from, e); }
        let s = if subject { self.primary()? } else {
            // Of a word that means nothing, say that first.
            if let T::Word(w) = self.peek().clone() && !GRAMMAR.contains(&w.as_str()) && !self.condition_follows() { return Err(self.unknown(&w)); }
            if self.peek() == &T::End || !matches!(self.peek(), T::Word(w) if !CLAUSES.contains(&w.as_str())) { return Err(self.expected("a condition, such as `f.lines > 50`, `f in \"src\"` or `f calls g`")); }
            self.mine(from)?
        };
        self.said(from, s)
    }
    fn on_path(&mut self, from: At, along: Along, n: usize, yes: bool) -> P<C> {
        let (along, a, b) = self.path(along, n)?;
        let avoid = if !yes && (self.eat("through") || self.eat("passes")) { Some(self.place()?) } else { self.avoiding()? };
        let c = C { at: from.to(self.last()), x: CondX::Path { along, from: a, to: b, avoid } };
        Ok(if yes { c } else { denied(c.at, c) })
    }
    fn rest(&self) -> &str { let a = self.here().from; let r = &self.src[a..]; r[..r.find('\n').unwrap_or(r.len())].trim() }
    fn place(&mut self) -> P<S> {
        if matches!(self.peek(), T::Word(w) if self.known(w)) && matches!(self.after(1), T::Sign(".")) && let T::Word(w) = self.after(2).clone() && matches!(w.as_str(), "entry" | "exit") {
            let at = self.here().to(self.t[self.i + 2].1);
            return Err(wrong(at, format!("`{w}` stands alone: it is that of the function in which the path runs")).or("find `CODE` x where execution path from x to exit avoiding `CODE`"));
        }
        if let T::Word(w) = self.peek().clone() && matches!(w.as_str(), "entry" | "exit") { let at = self.here(); self.next(); return Ok(S { at, x: SetX::Word(w) }); }
        self.primary()
    }
    fn predicate_follows(&self) -> bool { matches!(self.peek(), T::Sign(".")) || matches!(self.peek(), T::Word(w) if matches!(w.as_str(), "in" | "inside" | "has" | "is" | "are") || self.w.prop(w).is_some() && !CLAUSES.contains(&w.as_str())) || self.w.verb(&self.words()).is_some() || self.w.since(&self.words()).is_some() || self.said_before(0) }
    fn unknown(&self, w: &str) -> Problem {
        let at = self.here();
        if matches!(self.after(1), T::Sign(".")) && self.w.kind(w).is_none() { return wrong(at, format!("nothing is called `{w}` here; name it where you say what it is")).or(format!("(functions {w} where {w}.… )").replace(" )", ")")); }
        if let Some((_, why)) = self.w.later.iter().find(|l| l.0 == w) { return wrong(at, format!("`{w}` is not available yet: {why}")); }
        if w == "exists" { return wrong(at, "that there is one is said with a verb, or with a count").or("(functions g where …) calls f   or   count(functions g where …) > 0"); }
        let e = wrong(at, format!("nothing can be said with `{w}` here"));
        match nearest(w, self.w.props.iter().flat_map(|p| p.word.split('|')).chain(self.w.verbs.iter().flat_map(|p| p.word.split('|')))) {
            Some(n) => e.or(self.w.right(n)),
            // Whoever made a word up needs to see which there are.
            None => { let mut all: Vec<&str> = self.w.props.iter().map(|p| proper(p.word)).chain(self.w.verbs.iter().map(|v| proper(v.word))).collect(); all.sort_unstable(); all.dedup(); wrong(at, format!("nothing can be said with `{w}` here; there are {}", all.join(", "))) }
        }
    }
    /// `f.complexity at main`. On a line of its own, `at main` is a clause.
    fn then(&mut self) -> P<Option<String>> { if self.is("at") && !self.first_on_line() && !matches!(self.after(1), T::Hole(_)) { self.next(); Ok(Some(self.rev()?)) } else { Ok(None) } }
    /// What is said of a thing.
    fn said(&mut self, from: At, s: S) -> P<C> {
        let verb = matches!(self.peek(), T::Sign(".")) && self.dotted_verb();
        let mut dotted = self.sign(".");
        let at = self.here();
        if verb { let w = self.text(at).to_string(); self.old(at, format!("a verb stands by itself, without a dot: `f {w} …`")); dotted = false; }
        if self.eat("is") || self.eat("are") || self.eat("was") {
            let not = self.eat("not");
            if self.eat("empty") { self.old(at.to(self.last()), "that there is none is `nothing calls f`, or `count(…) = 0`"); return Ok(self.exists(from.to(self.last()), not, s)); }
            self.old(at, format!("leave out `{}`", self.text(at)));
            if not { let c = self.said(from, s)?; return Ok(denied(c.at, c)); }
        }
        if self.eat("not") { self.old(at, "`not` comes before the whole condition: `not f in …`"); let c = self.said(from, s)?; return Ok(denied(c.at, c)); }
        let end = |p: &Self| from.to(p.last());
        if let Some((w, n)) = self.w.since(&self.words()) {
            // `signature changed` is said of a property.
            let of = w.split_once(' ').is_some();
            if matches!(self.after(n), T::Word(x) if x == "since") {
                if of != dotted { let at = self.here(); self.old(at, format!("this is `f{}{w} since …`", if of { "." } else { " " })); }
                self.i += n + 1;
                let r = self.rev()?;
                return Ok(C { at: end(self), x: CondX::Since(s, w.into(), r) });
            }
            if !of { return Err(wrong(self.here(), format!("{w} since when?")).or(format!("{w} since \"main\""))); }
        }
        if !dotted {
            let (at, verb, was) = (self.here(), self.w.verb(&self.words()), self.w.was(&self.words()));
            // Whether the two change places.
            let how = if self.eat("in") { Some((How::In, false)) } else if self.eat("inside") { self.old(at, "the word is `in`"); Some((How::In, false)) } else if self.eat("has") { self.old(at, "say it from the inner thing: `… in f`"); Some((How::In, true)) }
            else if let Some((Was::Passive(v) | Was::Active(v), n)) = was && verb.is_none_or(|x| x.1 <= n) {
                self.i += n;
                let back = matches!(was, Some((Was::Passive(_), _)));
                let (w, many) = (v.trim_end_matches('+'), v.ends_with('+') | self.sign("+"));
                let v = format!("{w}{}", if many { "+" } else { "" });
                let what = self.text(at.to(self.last())).to_string();
                self.old(at.to(self.last()), if back { format!("instead of `f {what} g` say `g {v} f`") } else { format!("instead of `{what}` say `{v}`") });
                Some((How::Verb(w.into(), many), back))
            } else if let Some((v, n)) = verb { self.i += n; let used = at.to(self.last()); self.better(used, v); let many = self.sign("+"); Some((How::Verb(v.into(), many), false)) } else { None };
            if how.is_none() && let Some((Was::Say(s), _)) = was { return Err(wrong(at, format!("`{}` is said another way", self.w.was.iter().flat_map(|w| w.0.split('|')).find(|p| p.split(' ').eq(self.words().into_iter().take(p.split(' ').count()))).unwrap_or("this"))).or(s)); }
            if let Some((h, back)) = how {
                let at = self.here();
                if self.is("no") || self.is("not") { return Err(wrong(at, format!("say `not` before the whole: `not f {} …`", self.text(self.t[self.i - 1].1)))); }
                if self.eat("nothing") {
                    if !matches!(h, How::Verb(..)) { return Err(wrong(at, "`nothing` stands on one side of a verb").or("nothing calls f")); }
                    let any = word(at, "anything");
                    let c = C { at: end(self), x: if back { CondX::Is(any, h, s) } else { CondX::Is(s, h, any) } };
                    return Ok(denied(c.at, c));
                }
                if (self.is("any") || self.is("some") || self.is("a") && !self.known("a")) && !matches!(self.after(1), T::End) { self.next(); let w = self.text(at).to_string(); self.old(at, format!("leave out `{w}`")); }
                if let T::Word(n) = self.peek().clone() && n.len() < 3 && !self.known(&n) && self.w.kind(&n).is_none() && self.noun(&n).is_none() && !GRAMMAR.contains(&n.as_str()) {
                    let verb = self.text(self.t[self.i - 1].1);
                    return Err(wrong(self.here(), format!("nothing is called `{n}` yet; name it where you say what it is")).or(format!("{verb} (functions {n} where …)   or, to see both,   find functions f, {n}")));
                }
                let mut o = self.primary()?;
                // `nothing calls x.function`.
                if matches!(self.peek(), T::Sign(".")) && let T::Word(w) = self.after(1).clone() && self.w.around(&w) { self.next(); self.next(); o = S { at: o.at.to(self.last()), x: SetX::Around(o.into(), w) }; }
                // It would hold for the ends alone, and be read as all that is on the way.
                if matches!(h, How::In) && matches!(o.x, SetX::Path { .. }) { return Err(wrong(o.at, "a path is found by itself, which shows every step").or(format!("find {}", self.text(o.at)))); }
                if self.is("except") { return Err(wrong(self.here(), "say this after `where`").or("(functions g where … and not g in …)")); }
                if self.is("in") && let (SetX::Text(n), T::Text(p)) = (&o.x, self.after(1)) && matches!(h, How::Verb(..)) { return Err(wrong(self.here(), "say which one in ( )").or(format!("(functions g where g.name = {} and g in {})", quote(n), quote(p)))); }
                if self.eat("as") {return if back {self.bind_assertion(from,o,h,s)} else {self.bind_assertion(from,s,h,o)};}
                return Ok(C { at: end(self), x: if back { CondX::Is(o, h, s) } else { CondX::Is(s, h, o) } });
            }
        }
        let at = self.here();
        if let T::Word(w) = self.peek().clone() {
            if self.w.prop(&w).is_some() { let e = self.property(from, s)?; return self.valued(from, e); }
            if !GRAMMAR.contains(&w.as_str()) { return Err(self.unknown(&w)); }
        }
        // `g != f`: another thing, not only another name.
        if let T::Sign(x @ ("=" | "!=")) = *self.peek() {
            if matches!(self.after(1), T::Word(w) if self.known(w)) && !matches!(self.after(2), T::Sign(".")) {
                self.next();
                let o = self.primary()?;
                let c = C { at: end(self), x: CondX::Is(s, How::Same, o) };
                return Ok(if x == "=" { c } else { denied(c.at, c) });
            }
            if let T::Text(t) = self.after(1) { return Err(wrong(self.here(), "compare one of its properties, not the thing itself").or(format!("{}.{} {x} {}", self.text(s.at), if self.is_code(&s) { "text" } else if self.w.is_path(t) { "path" } else { "name" }, quote(t)))); }
        }
        // `$X = null` and the like, without a predicate.
        if matches!(self.peek(), T::Sign("=" | "!=" | "<" | ">" | "<=" | ">=")) { return Err(wrong(self.here(), "compare one of its properties, not the thing itself").or(format!("{}.{} {} …", self.text(s.at), if self.is_code(&s) { "text" } else { "name" }, self.text(self.here())))); }
        Err(wrong(at, self.expected("what is said of it, such as `f.lines > 50`, `f in \"src\"` or `f calls g`").say))
    }
    /// Code has no name, but a text: that of a pattern, or a part of it.
    fn is_code(&self, s: &S) -> bool { self.text(s.at).starts_with('$') || matches!(&s.x, SetX::Code(_)) || matches!(&s.x, SetX::Word(n) if self.coded.iter().any(|c| c.0 == *n)) }
    /// The property whose word is next, of `of`.
    fn property(&mut self, from: At, of: S) -> P<E> {
        let at = self.here();
        let T::Word(w) = self.peek().clone() else { return Err(self.expected("a property")) };
        let Some(p) = self.w.prop(&w) else {
            if let Some((_, why)) = self.w.later.iter().find(|l| l.0 == w) { return Err(wrong(at, format!("`{w}` is not available yet: {why}"))); }
            let e = wrong(at, format!("there is no property `{w}`"));
            return Err(match nearest(&w, self.w.props.iter().flat_map(|p| p.word.split('|'))) { Some(n) => e.or(self.w.right(n)), None => e });
        };
        self.next();
        self.better(at, p);
        let rev = self.then()?;
        Ok(E { at: from.to(self.last()), x: ExprX::Prop { of, word: p.into(), rev } })
    }
    fn valued(&mut self, from: At, e: E) -> P<C> {
        if matches!(self.peek(), T::Sign("=" | "!=" | "<" | "<=" | ">" | ">=")) || self.is("like") || self.is("contains") || self.is("not") && matches!(self.after(1), T::Word(w) if w == "like") { return self.compared(from, e); }
        if let (ExprX::Prop { of, word, .. }, true) = (&e.x, self.is("in")) {
            let at = self.here();
            // `f.path in "src"` is `f in "src"`.
            if let T::Text(s) = self.after(1).clone() {
                if !matches!(word.as_str(), "path" | "file" | "directory") { let e = wrong(at, format!("a thing is in a place, not its `{word}`")); return Err(if word == "function" { e.or(format!("{} in {}", self.text(of.at), quote(&s))) } else { e }); }
                let of = of.clone();
                self.next(); self.next();
                self.old(e.at, "the thing itself is in a place: `f in \"src\"`");
                return Ok(C { at: from.to(self.last()), x: CondX::Is(of, How::In, S { at: self.last(), x: SetX::Text(s) }) });
            }
            // `f.name in ("a", "b")`.
            if matches!(self.after(1), T::Sign("(")) && matches!(self.after(2), T::Text(_)) && matches!(self.after(3), T::Sign("," | ")")) {
                self.next(); self.next();
                let v = self.list(|p| p.expr())?;
                self.need(")", "after the values")?;
                self.old(at, "compare with each value: `f.name = \"a\" or f.name = \"b\"`");
                let all = from.to(self.last());
                let mut v: Vec<C> = v.into_iter().map(|x| C { at: all, x: CondX::Compare(e.clone(), Op::Eq, x) }).collect();
                return Ok(if v.len() == 1 { v.pop().unwrap() } else { C { at: all, x: CondX::Or(v) } });
            }
        }
        if matches!(self.peek(), T::Sign("-" | "+")) { return self.compared(from, e).map(|_| unreachable!("a difference is always refused")); }
        let ExprX::Prop { of, word, rev: None } = e.x else { return Err(self.expected("a comparison")) };
        // `f.file changed since main` speaks of a file, not of its name.
        if self.predicate_follows() && let Some(was) = self.noun(&word) { let s = if self.w.around(&word) { S { at: e.at, x: SetX::Around(of.into(), word) } } else { self.related(e.at, &word, was, false, of)? }; return self.said(from, s); }
        Ok(C { at: e.at, x: CondX::Flag(of, word) })
    }
    fn compared(&mut self, from: At, a: E) -> P<C> {
        let end = |p: &Self| from.to(p.last());
        let at = self.here();
        let not = self.eat("not");
        if not { self.old(at, "`not` comes before the whole condition: `not f.name like …`"); }
        let at = self.here();
        if (self.is("like") || self.is("contains")) && matches!(a.x, ExprX::Number(_) | ExprX::Real(_) | ExprX::Text(_)) { return Err(wrong(a.at, "this is a value, not anything that was found; a property comes first, as in `f.name like \"get*\"`")); }
        if self.eat("like") || self.is("contains") {
            let part = self.eat("contains");
            let T::Text(mut s) = self.peek().clone() else { return Err(self.expected("text in quotes")) };
            let to = self.here();
            self.next();
            if part { s = format!("*{s}*"); self.old(at, "this is `like \"*…*\"`"); }
            // A wildcard of SQL would quietly match nothing.
            else if !s.contains('*') && s.contains('%') { s = s.replace('%', "*"); self.old(to, "any text is `*`, not `%`"); }
            else if !s.contains(['*', '?']) && !s.is_empty() { s = format!("*{s}*"); self.old(to, "in `like` a `*` stands for any text; text as it is takes `=`"); }
            let c = C { at: end(self), x: CondX::Like(a, s) };
            return Ok(if not { denied(c.at, c) } else { c });
        }
        // `f.lines - f.lines at "main" >= 25`: what is added stands on the right.
        if matches!(self.peek(), T::Sign("-" | "+")) && matches!(a.x, ExprX::Prop { .. }) {
            let minus = self.here();
            if let Some((n, _)) = self.offset() {
                let p = wrong(minus, "what is added stands on the right side of the comparison");
                let op = self.peek().clone();
                self.next();
                let op = match op { T::Sign("=") => Op::Eq, T::Sign("!=") => Op::Ne, T::Sign("<") => Op::Lt, T::Sign("<=") => Op::Le, T::Sign(">") => Op::Gt, T::Sign(">=") => Op::Ge, _ => return Err(p) };
                let b = self.expr()?;
                return Err(match b.x { ExprX::Number(m) if m.checked_sub(n).is_some() => p.or(format!("{} {} {}", expr(&a), op.sign(), m - n)), ExprX::Prop { .. } => p.or(format!("{} {} {}", expr(&b), op.turned().sign(), expr(&E { at, x: ExprX::Plus(a.into(), n) }))), _ => p });
            }
            self.next();
            let from = self.expr()?;
            let op = self.peek().clone();
            let p = wrong(minus, "a difference is not a value here: add to the other side of the comparison");
            self.next();
            return Err(match (op, self.peek()) { (T::Sign(o @ ("=" | "!=" | "<" | "<=" | ">" | ">=")), T::Number(n)) if matches!(from.x, ExprX::Prop { .. }) => p.or(format!("{} {o} {} + {n}", expr(&a), expr(&from))), _ => p });
        }
        let op = match self.peek() { T::Sign("=") => Op::Eq, T::Sign("!=") => Op::Ne, T::Sign("<") => Op::Lt, T::Sign("<=") => Op::Le, T::Sign(">") => Op::Gt, T::Sign(">=") => Op::Ge, _ => return Err(self.expected("a comparison such as `>= 10`")) };
        self.next();
        // `f.exported = true` is `f.exported`.
        if let (T::Word(w), ExprX::Prop { of, word, rev: None }, Op::Eq | Op::Ne) = (self.peek().clone(), &a.x, op) && matches!(w.as_str(), "true" | "false") {
            self.next();
            self.old(self.last(), "this property is a condition by itself: `f.exported`, `not f.exported`");
            let c = C { at: end(self), x: CondX::Flag(of.clone(), word.clone()) };
            return Ok(if (w == "true") == (op == Op::Eq) { c } else { denied(c.at, c) });
        }
        let mut b = self.expr()?;
        if matches!(b.x, ExprX::Prop { .. }) && let Some((n, _)) = self.offset() { b = E { at: b.at.to(self.last()), x: ExprX::Plus(b.into(), n) }; }
        // `x.function = f`: the same thing, not only one of the same name.
        if let (ExprX::Prop { of, word, rev: None }, ExprX::Set(s), Op::Eq | Op::Ne) = (&a.x, &b.x, op) && self.w.around(word) {
            let c = C { at: end(self), x: CondX::Is(S { at: a.at, x: SetX::Around(of.clone().into(), word.clone()) }, How::Same, s.clone()) };
            return Ok(if op == Op::Eq { c } else { denied(c.at, c) });
        }
        for e in [&a, &b] { if let ExprX::Set(s) = &e.x { let path = matches!(&if std::ptr::eq(e, &a) { &b } else { &a }.x, ExprX::Prop { word, .. } if matches!(word.as_str(), "path" | "file" | "directory")); return Err(wrong(e.at, "this is a thing, not a value; compare one of its properties").or(format!("{}.{}", self.text(s.at), if path { "path" } else { "name" }))); } }
        let value = |e: &E| matches!(e.x, ExprX::Number(_) | ExprX::Real(_) | ExprX::Text(_));
        if value(&a) && value(&b) { return Err(wrong(end(self), "this compares two values, not anything that was found")); }
        if value(&a) { self.old(a.at, "a value comes second"); return Ok(C { at: end(self), x: CondX::Compare(b, op.turned(), a) }); }
        Ok(C { at: end(self), x: CondX::Compare(a, op, b) })
    }
    /// `+ 25` or `- 25`
    fn offset(&mut self) -> Option<(i64, At)> {
        let less = match self.peek() { T::Sign("+") => false, T::Sign("-") => true, _ => return None };
        let T::Number(n) = *self.after(1) else { return None };
        self.next(); self.next();
        Some((if less { -n } else { n }, self.last()))
    }
    fn expr(&mut self) -> P<E> { if self.is("sum") || self.is("max") { self.deeper(Self::expr_) } else { self.expr_() } }
    fn expr_(&mut self) -> P<E> {
        let from = self.here();
        let x = match self.peek().clone() {
            T::Number(_) if self.ago() => { let s = self.old_time()?; self.old(from.to(self.last()), format!("put this in quotes: \"{s}\"")); ExprX::Text(s) }
            T::Real(n) => { self.next(); ExprX::Real(n) }
            T::Sign("-") if matches!(self.after(1), T::Real(_)) => {
                self.next(); let T::Real(n) = *self.peek() else { unreachable!() };
                self.next(); ExprX::Real(Real::new(-n.get()).unwrap())
            }
            T::Number(n) => { self.next(); ExprX::Number(n) }
            T::Sign("-") if matches!(self.after(1), T::MinMagnitude) => { self.next(); self.next(); ExprX::Number(i64::MIN) }
            T::Sign("-") if matches!(self.after(1), T::Number(_)) => { self.next(); let T::Number(n) = self.peek().clone() else { unreachable!() }; self.next(); ExprX::Number(-n) }
            T::Date(d) => { self.next(); self.old(from, format!("put a date in quotes: \"{d}\"")); ExprX::Text(d) }
            T::Text(s) if !matches!(self.after(1), T::Sign(".")) => { self.next(); ExprX::Text(s) }
            T::Word(w) if w == "count" => { self.next(); if self.sign("(") { let s = if self.sign("*") { self.old(from, "the rows of a group are `count`"); None } else { Some(self.narrowed()?) }; self.need(")", "after what is counted")?; ExprX::Count(s) } else { ExprX::Count(None) } }
            T::Word(w) if matches!(w.as_str(), "sum" | "max") => { self.next(); self.need("(", "and a property")?; let e = self.expr()?; self.need(")", "after the property")?; if w == "sum" { ExprX::Sum(e.into()) } else { ExprX::Max(e.into()) } }
            T::Word(w) if self.route && w == "path" && !matches!(self.after(1), T::Word(x) if x == "of") => { self.next(); ExprX::Route }
            T::Word(w) if !self.known(&w) && w != "it" && self.w.prop(&w).is_some() => {
                if matches!(self.after(1), T::Word(x) if x == "of") {
                    // `function of `code`` is one of a set, `file of f` a word.
                    if self.noun(&w).is_some() && !matches!(self.after(2), T::Word(x) if x == "it" || self.known(x)) { return Ok(E { at: from, x: ExprX::Set(self.primary()?) }); }
                    let p = self.w.prop(&w).unwrap();
                    self.old(from, format!("this is `f.{p}`"));
                    self.next(); self.next();
                    let of = self.primary()?;
                    let rev = self.then()?;
                    return Ok(E { at: from.to(self.last()), x: ExprX::Prop { of, word: p.into(), rev } });
                }
                let s = self.mine(from)?;
                return self.property(from, s);
            }
            T::Word(_) | T::Sign("(") | T::Code(_) | T::Hole(_) | T::Text(_) => { let s = self.primary()?; if self.sign(".") { return self.property(from, s); } if let SetX::Text(t) = s.x { ExprX::Text(t) } else { ExprX::Set(s) } }
            _ => return Err(self.expected("a property such as `f.lines`, a number, or text in quotes")),
        };
        Ok(E { at: from.to(self.last()), x })
    }
}
/// Another name for a thing in what was made of a word.
fn renamed(c: &mut C, from: &str, to: &str) {
    match &mut c.x {
        CondX::And(v) => for c in v { renamed(c, from, to); },
        CondX::Not(c) => renamed(c, from, to),
        CondX::Is(a, _, b) => { rename(a, from, to); rename(b, from, to); }
        CondX::Compare(E { x: ExprX::Prop { of, .. }, .. }, ..) => rename(of, from, to),
        _ => {}
    }
}

// Back to text, in the one form we recommend.

impl std::fmt::Display for Query {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let mut out: Vec<String> = vec![];
        for (n, s, _) in &self.define { out.push(format!("define {n} = {}", narrowed(s))); }
        out.push(format!("find {}", self.find.iter().enumerate().map(|(i, (s, n))| match n {
            // `functions f, g`
            Some(n) if i > 0 && matches!(s.x, SetX::Word(_)) && self.find[i - 1].0 == *s => n.clone(),
            Some(n) => format!("{} {n}", set(s, true)), None => set(s, false),
        }).collect::<Vec<_>>().join(", ")));
        // Early, where it cannot be taken for the old value of a property.
        if let Some(r) = &self.at { out.push(format!("at {}", rev(r))); }
        if let Some(c) = &self.keep { out.push(format!("where {}", cond(c, false, "\n  "))); }
        let list = |v: &[E]| v.iter().map(expr).collect::<Vec<_>>().join(", ");
        if !self.group.is_empty() { out.push(format!("group by {}", list(&self.group))); }
        if let Some(c) = &self.having { let t = cond(c, false, " "); if self.group.is_empty() { out.push(format!("having {t}")); } else { *out.last_mut().unwrap() += &format!(" having {t}"); } }
        if !self.sort.is_empty() { out.push(format!("sort by {}", self.sort.iter().map(|(e, down)| format!("{}{}", expr(e), if *down { "" } else { " asc" })).collect::<Vec<_>>().join(", "))); }
        if let Some(n) = self.limit { out.push(format!("limit {n}")); }
        if !self.show.is_empty() { out.push(format!("show {}", list(&self.show))); }
        for (w, r) in [("new since", &self.new), ("gone since", &self.gone)] { if let Some(r) = r { out.push(format!("{w} {}", rev(r))); } }
        f.write_str(&out.join("\n"))
    }
}
fn quote(s: &str) -> String { format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")) }
fn rev(r: &str) -> String { quote(r) }
fn code(s: &str) -> String {
    let (mut run, mut most) = (0, 0);
    for c in s.chars() { run = if c == '`' { run + 1 } else { 0 }; most = most.max(run); }
    let f = "`".repeat(most + 1);
    if s.starts_with('`') || s.ends_with('`') { format!("{f} {s} {f}") } else { format!("{f}{s}{f}") }
}
fn narrowed(s: &S) -> String {
    let SetX::Where { set: of, name, cond: c } = &s.x else { return set(s, false) };
    format!("{}{}{}", set(of, false), name.as_ref().map_or(String::new(), |n| format!(" {n}")), c.as_ref().map_or(String::new(), |c| format!(" where {}", cond(c, false, " "))))
}
/// `inner` where only one thing without joining words may stand.
fn set(s: &S, inner: bool) -> String {
    match &s.x {
        SetX::Word(w) => w.clone(), SetX::Text(t) => quote(t), SetX::Code(c) => code(c),
        SetX::Part(h, of) => format!("${h} of {}", set(of, true)),
        SetX::Around(of, w) => format!("{}.{w}", subject(of)),
        SetX::Or(v) => { let t = v.iter().map(|s| set(s, true)).collect::<Vec<_>>().join(" or "); if inner { format!("({t})") } else { t } }
        SetX::Where { .. } => format!("({})", narrowed(s)),
        SetX::Path { along, from, to, avoid } => format!("{} path from {} to {}{}", along.word(), set(from, true), set(to, true), avoid.as_ref().map_or(String::new(), |a| format!(" avoiding {}", set(a, true)))),
    }
}
/// That it is not so. That there are none is written one way, `count(…) = 0`.
fn denied(at: At, c: C) -> C {
    match c.x {
        CondX::Compare(a @ E { x: ExprX::Count(_), .. }, Op::Gt, b @ E { x: ExprX::Number(0), .. }) => C { at, x: CondX::Compare(a, Op::Eq, b) },
        _ => C { at, x: CondX::Not(c.into()) },
    }
}
/// What a condition is about.
fn subject(s: &S) -> String { match &s.x { SetX::Part(..) | SetX::Path { .. } => format!("({})", set(s, false)), _ => set(s, true) } }
fn cond(c: &C, inner: bool, gap: &str) -> String {
    let wrap = |t: String| if inner { format!("({t})") } else { t };
    match &c.x {
        CondX::And(v) => wrap(v.iter().map(|c| cond(c, true, " ")).collect::<Vec<_>>().join(&format!("{}and ", if inner { " " } else { gap }))),
        CondX::Or(v) => wrap(v.iter().map(|c| cond(c, true, " ")).collect::<Vec<_>>().join(&format!("{}or ", if inner { " " } else { gap }))),
        CondX::Not(c) => match &c.x {
            CondX::Is(a, How::Same, b) => format!("{} != {}", subject(a), set(b, true)),
            CondX::Is(a, How::Verb(..), _) if is_any(a) => cond(c, true, " ").replacen("anything", "nothing", 1),
            CondX::Is(a, How::Verb(v, many), b) if is_any(b) => format!("{} {v}{} nothing", subject(a), if *many { "+" } else { "" }),
            _ => format!("not {}", cond(c, true, " ")),
        },
        CondX::Is(s, h, o) => format!("{} {} {}", subject(s), match h { How::In => "in".into(), How::Same => "=".into(), How::Verb(v, many) => format!("{v}{}", if *many { "+" } else { "" }) }, set(o, true)),
        CondX::Compare(a, op, b) => format!("{} {} {}", expr(a), op.sign(), expr(b)),
        CondX::Like(a, s) => format!("{} like {}", expr(a), quote(s)),
        CondX::Flag(s, w) => format!("{}.{w}", subject(s)),
        CondX::Since(s, w, r) => format!("{}{}{w} since {}", subject(s), if w.contains(' ') { "." } else { " " }, rev(r)),
        CondX::Path { along, from, to, avoid } => format!("{} path from {} to {}{}", along.word(), set(from, true), set(to, true), avoid.as_ref().map_or(String::new(), |a| format!(" avoiding {}", set(a, true)))),
    }
}
fn is_any(s: &S) -> bool { matches!(&s.x, SetX::Word(w) if w == "anything") }
fn expr(e: &E) -> String {
    match &e.x {
        ExprX::Number(n) => n.to_string(), ExprX::Real(n) => n.to_string(), ExprX::Text(t) => quote(t), ExprX::Route => "path".into(),
        ExprX::Prop { of, word, rev: r } => format!("{}{word}{}", format!("{}.", subject(of)), r.as_ref().map_or(String::new(), |r| format!(" at {}", rev(r)))),
        ExprX::Count(None) => "count".into(), ExprX::Count(Some(s)) => format!("count({})", narrowed(s)),
        ExprX::Sum(e) => format!("sum({})", expr(e)), ExprX::Max(e) => format!("max({})", expr(e)), ExprX::Set(s) => set(s, true),
        ExprX::Plus(e, n) => format!("{} {} {}", expr(e), if *n < 0 { '-' } else { '+' }, n.unsigned_abs()),
    }
}
/// Every hole that has a name, and the code it is in.
pub fn holes(code: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = code;
    while let Some(i) = rest.find('$') {
        rest = rest[i..].trim_start_matches('$');
        let n: String = rest.chars().take_while(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == '_').collect();
        if n.len() > 1 || n.chars().all(|c| c.is_ascii_uppercase()) && !n.is_empty() { if n != "_" && !out.contains(&n) { out.push(n.clone()); } }
        rest = &rest[n.len()..];
    }
    out
}
