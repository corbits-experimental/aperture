//! What a query that is refused was probably meant to be, as a whole query.
//!
//! In trials a model that was given back its whole query, corrected, went on
//! with one that ran twice as often as after an explanation or a piece of
//! syntax. So a [`Rule`] looks at the place of a mistake and writes the query
//! in another way, and the checker decides whether that helped. Rules know
//! nothing of each other: a query with several mistakes is mended by several
//! of them, one after another. Every name, number and piece of code in the query
//! must be left in what is given back ([`View::keeps`]), and nothing is suggested
//! that would be refused in its turn.

use crate::check::{Checked, check};
use crate::syntax::{At, GRAMMAR, Problem, T, lex, parse, understand};
use crate::words::Words;

/// What the project says of a query that is right in itself, such as names that
/// nothing has.
pub type Known<'a> = &'a dyn Fn(&Checked) -> Vec<Problem>;
/// The query as it is written here, or the first mistake and the text it is in.
fn read(src: &str, w: &Words, now: i64, known: Known) -> Result<String, (String, Problem)> {
    let first = |t: &str, v: Vec<Problem>| match v.into_iter().next() { Some(p) => Err((t.to_string(), p)), None => Ok(t.to_string()) };
    let (q, old) = match understand(src, w) { Ok(x) => x, Err(v) => return first(src, v) };
    let t = if old.is_empty() { src.to_string() } else { q.to_string() };
    match parse(&t, w) { Ok(q) => match check(&q, &t, w, now) { Ok(c) => first(&t, known(&c)), Err(v) => first(&t, v) }, Err(v) => first(&t, v) }
}
/// How many queries are tried, and how many mistakes one may have.
const TRIES: usize = 400;
const MISTAKES: usize = 6;

/// The whole query without this mistake and those after it, if that can be told.
pub fn mend(src: &str, p: &Problem, w: &Words, now: i64, known: Known) -> Option<String> {
    let (mut seen, mut left) = (vec![src.to_string()], TRIES);
    step(src, p, w, now, known, MISTAKES, &mut seen, &mut left)
}
fn step(src: &str, p: &Problem, w: &Words, now: i64, known: Known, deep: usize, seen: &mut Vec<String>, left: &mut usize) -> Option<String> {
    let v = View::new(src, p, w);
    let mut next = vec![];
    for t in RULES.iter().flat_map(|r| r(&v)) {
        if *left == 0 { return None; }
        if seen.contains(&t) || !v.keeps(&t) { continue; }
        *left -= 1;
        seen.push(t.clone());
        match read(&t, w, now, known) { Ok(t) => return Some(t), Err(e) => next.push(e) }
    }
    if deep == 0 { return None; }
    next.into_iter().find_map(|(t, p)| step(&t, &p, w, now, known, deep - 1, seen, left))
}

/// A query with a mistake in it.
struct View<'a> { src: &'a str, t: Vec<(T, At)>, p: &'a Problem, w: &'a Words, /// The token with the mistake.
    i: usize }
impl<'a> View<'a> {
    fn new(src: &'a str, p: &'a Problem, w: &'a Words) -> Self {
        let mut t = lex(src).0;
        if !matches!(t.last(), Some((T::End, _))) { t.push((T::End, At { from: src.len(), to: src.len() })); }
        let i = t.iter().position(|t| t.1.to > p.at.from).unwrap_or(t.len() - 1);
        View { src, t, p, w, i }
    }
    /// A token as it is written; nothing beyond the ends.
    fn at(&self, i: usize) -> &'a str { self.t.get(i).map_or("", |t| &self.src[t.1.from..t.1.to]) }
    fn before(&self, i: usize, n: usize) -> &'a str { i.checked_sub(n).map_or("", |i| self.at(i)) }
    fn is(&self, i: usize, any: &[&str]) -> bool { any.contains(&self.at(i)) }
    fn text(&self, a: usize, b: usize) -> &'a str { if a >= b { "" } else { &self.src[self.t[a].1.from..self.t[b - 1].1.to] } }
    /// The query with other text in place of the tokens from `a` until `b`.
    fn put(&self, a: usize, b: usize, new: &str) -> String {
        let (from, to) = (self.t[a].1.from, if b > a { self.t[b - 1].1.to } else { self.t[a].1.from });
        format!("{}{new}{}{}", &self.src[..from], if b > a { "" } else { " " }, &self.src[to..])
    }
    /// Is what the query says about the project still there? Only the place of
    /// the mistake may say something else, such as a name that was mistyped.
    fn keeps(&self, new: &str) -> bool {
        // Things that may be told in another way, such as calls by their code, are
        // the ones left out below. A name that the query gives to something is neither a name in the project
        // nor code.
        let named = |k: &usize| (self.kind(*k).is_some() || matches!(self.t[*k].0, T::Code(_))) && self.word(k + 1);
        if (0..self.t.len()).filter(named).any(|k| [format!("\"{}\"", self.at(k + 1)), format!("`{}(", self.at(k + 1))].iter().any(|n| new.contains(n) && !self.src.contains(n))) { return false; }
        let (all, new) = (new, plain(new));
        self.t.iter().filter(|t| t.1.to <= self.p.at.from || t.1.from >= self.p.at.to).all(|t| match &t.0 { T::Text(s) | T::Code(s) => new.contains(&plain(s)), T::Number(n) => new.contains(&n.to_string()), T::Word(w) if self.w.kind(w).is_some_and(|k| !matches!(crate::words::proper(k.word), "anything" | "calls" | "functions" | "people")) => new.contains(w.trim_end_matches('s')), _ => true })
            && self.invents_nothing(all)
    }
    /// Text and code in what is given back come from the query, not from an
    /// example of ours. What `changed` alone is measured against is `"main"`.
    fn invents_nothing(&self, new: &str) -> bool {
        let src = plain(self.src);
        lex(new).0.iter().all(|t| match &t.0 { T::Text(s) => s == "main" || s.ends_with(" ago") || src.contains(&plain(s)), T::Code(s) => src.contains(&plain(s)), _ => true })
    }
    fn word(&self, i: usize) -> bool { matches!(self.t.get(i), Some((T::Word(w), _)) if !GRAMMAR.contains(&w.as_str())) }
    /// `functions`, also `function`.
    fn kind(&self, i: usize) -> Option<&'static str> {
        let w = self.at(i);
        self.w.kind(w).or_else(|| self.w.kind(&format!("{w}s"))).map(|k| crate::words::proper(k.word))
    }
    fn verb(&self, i: usize) -> bool { let v: Vec<&str> = (i..i + 3).map(|i| self.at(i)).collect(); self.word(i) && self.w.verb(&v).is_some() }
    /// Where the condition that goes on at `i` ends: at a clause, or at a `)` that was open before.
    fn end(&self, mut i: usize) -> usize {
        let mut open = 0;
        while i < self.t.len() - 1 {
            match self.at(i) { "(" => open += 1, ")" if open == 0 => return i, ")" => open -= 1, w if open == 0 && ["where", "group", "sort", "order", "limit", "show", "having", "new", "gone"].contains(&w) => return i, _ => {} }
            i += 1;
        }
        i
    }
    /// The `)` that belongs to this `(`.
    fn closes(&self, i: usize) -> Option<usize> { let mut open = 0; (i..self.t.len()).find(|c| { match self.at(*c) { "(" => open += 1, ")" => open -= 1, _ => {} } open == 0 }) }
    /// The `(` around this place.
    fn around(&self, i: usize) -> Option<usize> { (0..i).rev().find(|o| self.at(*o) == "(" && self.closes(*o).is_some_and(|c| c >= i)) }
    /// A letter that nothing is called by yet.
    fn name(&self, like: &str) -> String { [like, "g", "h", "k", "m", "n", "v"].into_iter().find(|n| !self.t.iter().any(|t| matches!(&t.0, T::Word(w) if w == n))).unwrap_or("other").to_string() }
}

/// Other ways to write a query, for one kind of mistake.
type Rule = fn(&View) -> Vec<String>;
const RULES: &[Rule] = &[kind_in_quotes, code_as_condition, ends, other_name, lifted, suggested, quoted, exists, set, early_end, code, so_long_ago, reachable, truth, elsewhere, parameters, end_of_path, changed_ones, function_like, counted, count_again, by_count, then_not_now, not_later, inner_find, many_steps, other_file, contains, named_code, taken_name, owns, uses, by_name, same_place, some, one_too_many, avoided, any_name, to_any];

/// What the message says to write there.
fn suggested(v: &View) -> Vec<String> {
    let Some(s) = &v.p.instead else { return vec![] };
    // Of two short names, one is not a slip of the other.
    if s.contains('…') || s.contains("   ") || s.contains("`code(") || v.word(v.i) && v.at(v.i).len() < 3 && s.len() < 3 { return vec![]; }
    if s.starts_with("find ") || s.starts_with("define ") { return vec![s.clone()]; }
    let s = s.split_once("\" for a ").map_or(s.clone(), |(s, _)| format!("{s}\""));
    vec![format!("{}{s}{}", &v.src[..v.p.at.from], &v.src[v.p.at.to..])]
}
/// `exists functions g where …`, `not any file g where …`: a count.
fn exists(v: &View) -> Vec<String> {
    (0..v.t.len()).filter(|i| v.is(*i, &["exists", "exist", "any", "some", "no"])).filter_map(|i| {
        let inner = v.at(i + 1) == "(";
        let k = i + 1 + usize::from(inner);
        let (kind, name) = match v.kind(k) { Some(kind) if v.word(k + 1) => (kind, k + 1), None if v.word(k) && v.at(k + 1) == "where" => ("anything", k), _ => return None };
        if v.at(name + 1) != "where" { return None; }
        let e = v.end(name + 2);
        if inner && v.at(e) != ")" { return None; }
        let none = v.at(i) == "no" || v.before(i, 1) == "not";
        Some(v.put(if v.before(i, 1) == "not" { i - 1 } else { i }, e + usize::from(inner), &format!("count({kind} {}) {}", v.text(name, e), if none { "= 0" } else { "> 0" })))
    }).collect()
}
/// `c in functions f where …`: a set with a condition stands in ( ).
fn set(v: &View) -> Vec<String> {
    (1..v.t.len()).filter(|k| v.word(k + 1) && v.at(k + 2) == "where" && !matches!(v.before(*k, 1), "find" | "(" | ",") && !v.is(k - 1, &["exists", "any", "some", "no"])).filter_map(|k| {
        let mut e = v.end(k + 3);
        if v.before(k, 1) == "from" { e = (k..e).find(|t| v.at(*t) == "to").unwrap_or(e); }
        Some(v.put(k, e, &format!("({} {})", v.kind(k)?, v.text(k + 1, e))))
    }).collect()
}
/// `(functions g where not g.is_test calls f)`: the ( ) end before the verb.
fn early_end(v: &View) -> Vec<String> {
    if !v.verb(v.i) { return vec![]; }
    let Some((_, c)) = v.around(v.i).and_then(|o| Some((o, v.closes(o)?))) else { return vec![] };
    let t = v.put(c, c + 1, "");
    let at = v.t[v.i].1.from;
    vec![format!("{}) {}", t[..at].trim_end(), &t[at..])]
}
/// `f calls+ "fetch($$$)"`: code that the function has, or one that it reaches.
fn code(v: &View) -> Vec<String> {
    let written = |i: usize| match &v.t.get(i)?.0 { T::Text(s) | T::Code(s) if !s.contains(['*', '/', '#', '`', ' ']) || s.contains('(') => Some(if let Some(s) = s.strip_suffix("()") { format!("{s}($$$)") } else if s.contains('(') { s.clone() } else { format!("{s}($$$)") }), _ => None };
    let (i, many) = (v.i, v.before(v.i, 1) == "+");
    let s = i.wrapping_sub(2 + usize::from(many));
    if !matches!(v.before(i, 1 + usize::from(many)), "calls" | "uses") || !v.word(s) || v.before(s, 1) == "." { return vec![]; }
    let (Some(c), f, g) = (written(i), v.at(s), v.name("g")) else { return vec![] };
    vec![v.put(s, i + 1, &if many { format!("(`{c}` in {f} or {f} calls+ (functions {g} where `{c}` in {g}))") } else { format!("`{c}` in {f}") })]
}
/// `now - 90 days`.
fn so_long_ago(v: &View) -> Vec<String> {
    (0..v.t.len()).filter_map(|i| {
        let n = i + if v.at(i + 1) == "(" && v.at(i + 2) == ")" { 4 } else { 2 };
        if !v.is(i, &["now", "date", "today"]) || v.before(n, 1) != "-" || !matches!(v.t.get(n), Some((T::Number(_), _))) || !v.word(n + 1) { return None; }
        let ago = format!("\"{} {} ago\"", v.at(n), v.at(n + 1));
        Some(if v.before(i, 1) == "(" && v.at(n + 2) == ")" { v.put(i - 1, n + 3, &ago) } else { v.put(i, n + 2, &ago) })
    }).collect()
}
/// `f is reachable from "main"`, `f reaches "save"`.
fn reachable(v: &View) -> Vec<String> {
    (1..v.t.len()).filter_map(|i| {
        let is = usize::from(matches!(v.before(i, 1), "is" | "are"));
        let s = i.checked_sub(1 + is)?;
        let thing = |i: usize| if v.at(i) == "(" { v.closes(i).map(|c| c + 1) } else { (v.word(i) || matches!(v.t.get(i), Some((T::Text(_), _)))).then_some(i + 1) };
        if !v.word(s) && !matches!(v.t[s].0, T::Text(_)) { return None; }
        match v.at(i) {
            "reachable" | "reached" if v.is(i + 1, &["from", "by"]) => { let e = thing(i + 2)?; Some(v.put(s, e, &format!("{} calls+ {}", v.text(i + 2, e), v.at(s)))) }
            "reaches" | "reach" => Some(v.put(i, i + 1, "calls+")),
            _ => None,
        }
    }).collect()
}
/// `… is false`, `… = true`.
fn truth(v: &View) -> Vec<String> {
    (1..v.t.len()).filter(|i| v.is(*i, &["true", "false"]) && v.is(i - 1, &["is", "=", "=="])).map(|i| {
        let mut open = 0;
        let from = (0..i - 1).rev().find(|a| { match v.at(*a) { ")" => open += 1, "(" => open -= 1, _ => {} } open < 0 || open == 0 && v.is(*a, &["and", "or", "where", "not"]) }).map_or(0, |a| a + 1);
        v.put(from, i + 1, &format!("{}{}", if v.at(i) == "false" { "not " } else { "" }, v.text(from, i - 1)))
    }).collect()
}
/// `f.risk`, which its file has; `x.owner`, which its function has.
fn elsewhere(v: &View) -> Vec<String> {
    let Some(i) = (v.i..v.t.len().min(v.i + 4)).find(|i| *i > 0 && v.before(*i, 1) == "." && v.w.prop(v.at(*i)).is_some()) else { return vec![] };
    if !v.p.say.contains("known of") { return vec![]; }
    ["file", "function"].iter().map(|w| v.put(i, i + 1, &format!("{w}.{}", v.at(i)))).collect()
}
/// Names that other tools have for our properties.
const NAMES: &[(&str, &str)] = &[("params", "parameters"), ("param_count", "parameters"), ("arity", "parameters"), ("loc", "lines"), ("length", "lines"), ("line_count", "lines"), ("size", "lines"), ("dir", "directory"), ("folder", "directory"), ("filename", "path"), ("filepath", "path"),
    ("test", "is_test"), ("contributor", "author"), ("cyclomatic", "complexity"), ("commits", "changes"), ("churn", "changes"), ("content", "text"), ("comment", "text"), ("bugfix", "is_fix"), ("sig", "signature")];
fn other_name(v: &View) -> Vec<String> {
    // All at once, from the last to the first.
    let mut t = v.src.to_string();
    for i in (2..v.t.len()).rev().filter(|i| v.before(*i, 1) == "." && v.word(*i)) {
        let (w, of) = (v.at(i), v.before(i, 2));
        let mut put = |b: usize, new: &str| t.replace_range(v.t[i].1.from..v.t[b - 1].1.to, new);
        if matches!(w, "caller" | "callee") {
            // Of a function, these are other things.
            if !(1..v.t.len()).any(|k| v.kind(k) == Some("calls") && v.at(k + 1) == of) { continue; }
            if w == "caller" { put(i + 1, "function"); } else { put(if v.at(i + 1) == "." && v.at(i + 2) == "name" { i + 3 } else { i + 1 }, "name"); }
        } else if let Some((_, ours)) = NAMES.iter().find(|n| n.0 == w) { put(i + 1, ours); }
        // `f.complexity_at_main`
        else if let Some((p, rev)) = w.split_once("_at_") && v.w.prop(p).is_some() { put(i + 1, &format!("{p} at \"{rev}\"")); }
        else if let Some(p) = w.strip_suffix("_changed") { put(i + 1, &format!("{p} changed")); }
    }
    if t == v.src { vec![] } else { vec![t] }
}
/// The ends of an execution path: `f.start`, `function entry`, `the end`.
fn ends(v: &View) -> Vec<String> {
    let mut out = vec![];
    for i in (0..v.t.len()).filter(|i| v.at(*i) == "path" && v.before(*i, 1) == "execution" && v.at(i + 1) == "from") {
        let Some(to) = (i + 2..v.t.len()).find(|t| v.at(*t) == "to") else { continue };
        let says = |a: usize, b: usize, any: &[&str]| b > a + 1 && (a..b).all(|i| !matches!(v.t[i].0, T::Code(_) | T::Text(_))) && (a..b).any(|i| v.is(i, any));
        let function = |a: usize| (0..v.t.len()).any(|k| v.kind(k) == Some("functions") && v.at(k + 1) == v.at(a));
        if to == i + 3 && function(i + 2) || says(i + 2, to, &["start", "entry", "beginning", "function", "begin"]) { out.push(v.put(i + 2, to, "entry")); }
        let e = (to + 1..v.t.len()).find(|e| v.is(*e, &["avoiding", "and", "or", "where", ")", "show", "sort", "limit", ""])).unwrap_or(v.t.len() - 1);
        if says(to + 1, e, &["end", "exit", "return", "function"]) { out.push(v.put(to + 1, e, "exit")); }
    }
    out
}
/// A path from `f.parameters`, or from `parameters of functions f where …`.
fn parameters(v: &View) -> Vec<String> {
    let Some(from) = (1..v.t.len()).find(|i| v.at(*i) == "from" && v.before(*i, 1) == "path") else { return vec![] };
    let Some(to) = (from + 1..v.t.len()).find(|t| v.at(*t) == "to") else { return vec![] };
    let Some(i) = (from + 1..to).find(|i| v.is(*i, &["parameter", "parameters", "params"])) else { return vec![] };
    let p = v.name("p");
    let of = |f: &str, c: &str| format!("({} where {})", format_args!("parameters {p}"), c.replace(&format!("{f}."), &format!("{p}.function.")));
    // The condition stands with the functions, or at the end of the query.
    if v.at(i + 1) == "of" && let Some(w) = (i + 2..to).find(|w| v.at(*w) == "where") { return vec![v.put(from + 1, to, &of(v.at(w - 1), v.text(w + 1, v.end(w + 1).min(to))))]; }
    if v.before(i, 1) == "." && i == from + 3 && let Some(w) = (to..v.t.len()).find(|w| v.at(*w) == "where") {
        let e = v.end(w + 1);
        let t = v.put(w, e, "");
        return vec![format!("{}{}{}", &t[..v.t[from + 1].1.from], of(v.at(from + 1), v.text(w + 1, e)), &t[v.t[to - 1].1.to..])];
    }
    vec![]
}
/// `data path from A to B where path.end in …`, `… to B in functions f where …`:
/// what it ends at needs a name.
fn end_of_path(v: &View) -> Vec<String> {
    if !(v.at(0) == "find" && v.at(2) == "path") { return vec![]; }
    let x = v.name("x");
    let Some(w) = (3..v.t.len()).find(|i| v.is(*i, &["where", "in"])) else { return vec![] };
    if v.word(w - 1) { return vec![]; }
    if v.at(w) == "in" { return vec![v.put(w, w, &format!("{x} where {x}"))]; }
    // From the last to the first, so that the places before stay where they are.
    let mut t = v.src.to_string();
    for i in (w + 1..v.t.len()).rev().filter(|i| v.at(*i) == "path" && !matches!(v.before(*i, 1), "call" | "data" | "execution" | ".")) {
        let e = if v.at(i + 1) == "." && v.is(i + 2, &["end", "target", "last", "to", "sink", "destination"]) { i + 3 } else { i + 1 };
        t = format!("{}{x}{}{}", &t[..v.t[i].1.from], if v.is(e, &["changed", "added"]) { ".function" } else { "" }, &t[v.t[e - 1].1.to..]);
    }
    if t == v.src { return vec![]; }
    let at = v.t[w].1.from;
    vec![format!("{}{x} {}", &t[..at], &t[at..])]
}
/// `functions changed since "main"`, `functions that changed since "main"`.
fn changed_ones(v: &View) -> Vec<String> {
    (1..v.t.len()).filter_map(|k| {
        let kind = v.kind(k)?;
        let c = k + 1 + usize::from(v.is(k + 1, &["that", "which", "where"]));
        if !v.is(c, &["changed", "added"]) || v.at(c + 1) != "since" { return None; }
        let f = v.name("f");
        Some(v.put(k, c + 3, &format!("({kind} {f} where {f} {})", v.text(c, c + 3))))
    }).collect()
}
/// `owner(x.file)`: a property is said after a dot.
fn function_like(v: &View) -> Vec<String> {
    (1..v.t.len()).filter(|i| v.word(*i) && v.w.prop(v.at(*i)).is_some() && v.before(*i, 1) != "." && v.at(i + 1) == "(").filter_map(|i| {
        let c = v.closes(i + 1)?;
        Some(v.put(i, c + 1, &format!("{}.{}", v.text(i + 2, c), v.at(i))))
    }).collect()
}
/// `f calls+ "tests"`: the kind, and nothing of this name.
fn kind_in_quotes(v: &View) -> Vec<String> {
    match v.t.get(v.i) { Some((T::Text(s), _)) if v.w.kind(s).is_some() && v.p.say.contains("the project has no") => vec![v.put(v.i, v.i + 1, s)], _ => vec![] }
}
/// `f calls chargeCard`.
fn quoted(v: &View) -> Vec<String> {
    if !v.p.say.contains("not available") && v.word(v.i) && v.at(v.i + 1) != "." && v.before(v.i, 1) != "." && v.w.kind(v.at(v.i)).is_none() { vec![v.put(v.i, v.i + 1, &format!("\"{}\"", v.at(v.i)))] } else { vec![] }
}
/// `count(f.parameters)` is a number already.
fn counted(v: &View) -> Vec<String> {
    (0..v.t.len()).filter(|i| v.at(*i) == "count" && v.at(i + 1) == "(" && v.at(i + 3) == "." && v.at(i + 5) == ")").map(|i| v.put(i, i + 6, v.text(i + 2, i + 5))).collect()
}
/// `where count(commits c where …) > 5 sort by count`: the same count again.
fn count_again(v: &View) -> Vec<String> {
    let Some((i, c)) = (0..v.t.len()).filter(|i| v.at(*i) == "count" && v.at(i + 1) == "(" && v.at(i + 4) == "where").find_map(|i| Some((i, v.closes(i + 1)?))).filter(|(i, c)| v.i < *i || v.i > *c) else { return vec![] };
    let e = match v.at(v.i + 1) { "(" if v.word(v.i + 2) && v.at(v.i + 3) == ")" => v.i + 4, "(" => return vec![], _ => v.i + 1 };
    // `count(f)`: the mistake is what stands in it.
    if v.at(v.i) == "count" { vec![v.put(v.i, e, v.text(i, c + 1))] } else if v.before(v.i, 2) == "count" && v.before(v.i, 1) == "(" && v.at(v.i + 1) == ")" { vec![v.put(v.i - 2, v.i + 2, v.text(i, c + 1))] } else { vec![] }
}
/// `group by count(…)`: each thing is a row, with its count.
fn by_count(v: &View) -> Vec<String> {
    (0..v.t.len()).filter(|i| v.at(*i) == "group" && v.at(i + 1) == "by" && v.at(i + 2) == "count" && v.at(i + 3) == "(").filter_map(|i| Some(v.put(i, v.closes(i + 3)? + 1, ""))).collect()
}
/// `C at "v1.0" and not C`: what held then and no longer does.
fn then_not_now(v: &View) -> Vec<String> {
    (1..v.t.len()).filter(|i| v.at(*i) == "at" && matches!(v.t.get(i + 1), Some((T::Text(_), _))) && v.at(i + 2) == "and" && v.at(i + 3) == "not").filter_map(|i| {
        let from = (0..i).rev().find(|a| v.is(*a, &["where", "and"]))? + 1;
        let n = i - from;
        if (0..n).any(|k| v.at(from + k) != v.at(i + 4 + k)) { return None; }
        let mut e = i + 4 + n;
        if v.at(e) == "now" { e += 1; } else if v.at(e) == "at" { e += 2; }
        Some(format!("{} gone since {}", v.put(i, e, "").trim_end(), v.at(i + 1)))
    }).collect()
}
/// `g.file not changed since "main"`: `not` comes first.
fn not_later(v: &View) -> Vec<String> {
    (1..v.t.len()).filter(|i| v.at(*i) == "not" && (v.word(i - 1) || matches!(v.t[i - 1].0, T::Text(_))) ).filter_map(|i| {
        let mut a = i - 1;
        while a >= 2 && v.at(a - 1) == "." { a -= 2; }
        Some(v.put(a, i + 1, &format!("not {}", v.text(a, i))))
    }).collect()
}
/// `f in (find functions g where …)`.
fn inner_find(v: &View) -> Vec<String> { (1..v.t.len()).filter(|i| v.at(*i) == "find" && v.before(*i, 1) == "(").map(|i| v.put(i, i + 1, "")).collect() }
/// `calls*`.
fn many_steps(v: &View) -> Vec<String> { (1..v.t.len()).filter(|i| v.at(*i) == "*" && v.verb(i - 1)).map(|i| v.put(i, i + 1, "+")).collect() }
/// `not x in t.path`: in another file.
fn other_file(v: &View) -> Vec<String> {
    (1..v.t.len()).filter(|i| v.at(*i) == "in" && v.word(i - 1) && v.word(i + 1) && v.at(i + 2) == "." && v.is(i + 3, &["path", "file"])).map(|i| {
        let not = v.before(i, 2) == "not";
        v.put(i - 1 - usize::from(not), i + 4, &format!("{}.file {} {}.file", v.at(i - 1), if not { "!=" } else { "=" }, v.at(i + 1)))
    }).collect()
}
/// `t contains c`.
fn contains(v: &View) -> Vec<String> {
    (1..v.t.len()).filter(|i| v.at(*i) == "contains" && v.word(i - 1) && v.before(*i, 2) != "." && (v.word(i + 1) || matches!(v.t.get(i + 1), Some((T::Code(_), _))))).map(|i| v.put(i - 1, i + 2, &format!("{} in {}", v.at(i + 1), v.at(i - 1)))).collect()
}
/// `find calls c where c matches `code` and …`: the code is what is looked for.
fn code_as_condition(v: &View) -> Vec<String> {
    // `c.name = "JSON.parse"`
    if v.at(0) == "find" && v.kind(1) == Some("calls") && v.at(3) == "where" && v.at(4) == v.at(2) && v.at(5) == "." && v.is(6, &["name", "text"]) && v.is(7, &["=", "like"]) && let Some((T::Text(s), _)) = v.t.get(8)
        && let s = s.trim_matches('*') && s.contains('.') && s.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$')) {
        let and = v.at(9) == "and";
        return vec![v.put(1, 9 + usize::from(and), &format!("`{s}($$$)` {}{}", v.at(2), if and { " where" } else { "" }))];
    }
    if v.at(0) != "find" || !matches!(v.kind(1), Some("calls" | "anything")) || v.at(3) != "where" || v.at(4) != v.at(2) || !v.is(5, &["like", "matches", "is", "=", "calls"]) || !matches!(v.t.get(6), Some((T::Code(_), _))) { return vec![]; }
    let and = v.at(7) == "and";
    vec![v.put(1, 7 + usize::from(and), &format!("{} {}{}", v.at(6), v.at(2), if and { " where" } else { "" }))]
}
/// `find execution path from entry to `save($X)` avoiding `check($X)``: `$X` is
/// the same in both only if the first has a name.
fn named_code(v: &View) -> Vec<String> {
    let Some(to) = (3..v.t.len()).find(|i| v.at(*i) == "to") else { return vec![] };
    if v.at(0) != "find" || v.at(2) != "path" || v.at(to + 2) != "avoiding" || !matches!(v.t.get(to + 1), Some((T::Code(_), _))) { return vec![]; }
    let x = v.name("x");
    vec![format!("find {} {x} where {} {x} {}", v.at(to + 1), v.text(1, to + 1), v.text(to + 2, v.t.len() - 1))]
}
/// `files file where file uses f`: a word of the language as a name.
fn taken_name(v: &View) -> Vec<String> {
    (1..v.t.len()).filter(|k| v.kind(*k).is_some() && v.kind(k + 1).is_some() && v.at(k + 2) == "where").map(|k| {
        let (old, new) = (v.at(k + 1), v.name("x"));
        let mut t = v.src.to_string();
        for i in (k + 1..v.t.len()).rev().filter(|i| v.at(*i) == old && v.before(*i, 1) != ".") { t.replace_range(v.t[i].1.from..v.t[i].1.to, &new); }
        t
    }).collect()
}
/// `p owns f`.
fn owns(v: &View) -> Vec<String> { (1..v.t.len()).filter(|i| v.is(*i, &["owns", "owned"]) && v.word(i - 1) && v.word(i + 1)).map(|i| v.put(i - 1, i + 2, &format!("{}.owner = {}.name", v.at(i + 1), v.at(i - 1)))).collect() }
/// `x imports f` of a function: only files are imported.
fn uses(v: &View) -> Vec<String> { if v.p.say.starts_with("`imports` ") { (1..v.t.len()).filter(|i| v.at(*i) == "imports").map(|i| v.put(i, i + 1, "uses")).collect() } else { vec![] } }
/// `f calls (functions g where …) show f, g`, `exists g where … show f, g`: rows
/// of two.
fn lifted(v: &View) -> Vec<String> {
    let g = v.at(v.i);
    let Some(w) = (0..v.t.len()).find(|i| v.at(*i) == "where") else { return vec![] };
    if !v.word(v.i) || g.len() > 2 || v.at(0) != "find" || !v.p.say.starts_with("nothing is called") { return vec![]; }
    let Some(k) = (w..v.i).find(|k| v.at(k + 1) == g && v.at(k + 2) == "where") else { return vec![] };
    let (kind, open) = match v.kind(k) { Some(kind) => (kind, k - 1), None if v.at(k) == "exists" => ("anything", k), None => return vec![] };
    let t = if v.at(open) == "exists" { let e = v.end(k + 3); v.put(open, e, v.text(k + 3, e)) } else {
        let Some(c) = (v.at(open) == "(").then(|| v.closes(open)).flatten() else { return vec![] };
        let inner = v.text(k + 3, c);
        if v.verb(open - 1) || v.before(open, 1) == "+" { v.put(open, c + 1, &format!("{g} and {inner}")) } else if matches!(v.before(open, 1), "and" | "where") { v.put(open, c + 1, inner) } else { return vec![] }
    };
    let at = v.t[w].1.from;
    vec![format!("{}, {kind} {g} {}", t[..at].trim_end(), &t[at..])]
}
/// `c.author.name`, `c.author = p` and `c touches p` of a person: people are
/// told by their names.
fn by_name(v: &View) -> Vec<String> {
    let mut out: Vec<String> = (2..v.t.len()).filter(|i| v.at(*i) == "name" && v.before(*i, 1) == "." && v.is(i - 2, &["owner", "author"])).map(|i| v.put(i - 1, i + 1, "")).collect();
    if v.p.say.starts_with("`touches` needs") && v.word(v.i) && v.before(v.i, 1) == "touches" && v.word(v.i - 2) { out.push(v.put(v.i - 2, v.i + 1, &format!("{}.author = {}.name", v.before(v.i, 2), v.at(v.i)))); }
    out
}
/// `f = x.function`: `x` stands in it.
fn same_place(v: &View) -> Vec<String> {
    (1..v.t.len()).filter(|i| v.at(*i) == "=").filter_map(|i| {
        if v.word(i - 1) && v.before(i, 2) != "." && v.word(i + 1) && v.at(i + 2) == "." && v.at(i + 3) == "function" && v.at(i + 4) != "." { return Some(v.put(i - 1, i + 4, &format!("{} in {}", v.at(i + 1), v.at(i - 1)))); }
        (i > 3 && v.before(i, 1) == "function" && v.before(i, 2) == "." && v.word(i + 1) && v.at(i + 2) != ".").then(|| v.put(i - 3, i + 2, &format!("{} in {}", v.at(i - 3), v.at(i + 1))))
    }).collect()
}
/// `where count(…)` alone: there are some.
fn some(v: &View) -> Vec<String> { if v.p.say.contains("a comparison") && v.before(v.i, 1) == ")" { vec![v.put(v.i, v.i, " > 0")] } else { vec![] } }
/// Letters and digits only, all small.
fn plain(s: &str) -> String { s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect() }
/// `f in (functions g where …) calls f`: the set does it, and `f` is not in it.
fn one_too_many(v: &View) -> Vec<String> {
    (1..v.t.len()).filter(|i| v.at(*i) == "in" && v.word(i - 1) && v.before(*i, 2) != "." && v.at(i + 1) == "(").filter_map(|i| { let c = v.closes(i + 1)?; v.verb(c + 1).then(|| v.put(i - 1, i + 1, "")) }).collect()
}
/// `… to `run($$$)` x avoiding `check($$$)`` and `not path contains `check($$$)``.
fn avoided(v: &View) -> Vec<String> {
    let Some(to) = (1..v.t.len()).find(|i| v.at(*i) == "to") else { return vec![] };
    // Before the name of the end.
    let at = if v.at(to + 1) == "(" { v.closes(to + 1).map_or(to + 2, |c| c + 1) } else { to + 2 };
    let mut out = vec![];
    if v.word(at) && v.at(at + 1) == "avoiding" { out.push(v.put(at, at + 3, &format!("avoiding {} {}", v.at(at + 2), v.at(at)))); }
    for i in (at..v.t.len()).filter(|i| v.at(*i) == "not") {
        let Some(c) = (match () { () if v.at(i + 1) == "path" && v.is(i + 2, &["contains", "has", "includes"]) => Some(i + 3), () if v.at(i + 2) == "in" && v.is(i + 3, &["path", "x"]) => Some(i + 1), () => None }).filter(|c| matches!(v.t.get(*c).map(|t| &t.0), Some(T::Code(_)))) else { continue };
        let e = i + 4;
        // With the `and` or the `where` that led to it.
        let (a, e) = if v.at(e) == "and" { (i, e + 1) } else { (i - 1, e) };
        let rest = v.put(a, e, "");
        let from = v.t[at].1.from;
        out.push(format!("{}avoiding {} {}", &rest[..from], v.at(c), &rest[from..]));
    }
    out
}
/// `router.<anything>(x)`: `$X` stands for any one part.
fn any_name(v: &View) -> Vec<String> {
    let mut t = v.src.to_string();
    for (_, at) in v.t.iter().rev().filter(|t| matches!(t.0, T::Code(_))) {
        let mut code = v.src[at.from..at.to].to_string();
        while let Some((a, b)) = code.find('<').and_then(|a| Some((a, a + code[a..].find('>')?))).filter(|(a, b)| b > &(a + 1) && code[a + 1..*b].chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) {
            let name = code[a + 1..b].to_ascii_uppercase();
            code.replace_range(a..=b, &format!("${name}"));
        }
        t.replace_range(at.from..at.to, &code);
    }
    if t == v.src { vec![] } else { vec![t] }
}
/// `find call path from "main" to "x" where x in "src"`: not a path to one
/// thing, but all that can be got to.
fn to_any(v: &View) -> Vec<String> {
    if v.at(0) != "find" || v.at(1) != "call" || v.at(2) != "path" || v.at(3) != "from" { return vec![]; }
    let Some(to) = (4..v.t.len()).find(|i| v.at(*i) == "to") else { return vec![] };
    let x = v.at(to + 1).trim_matches('"');
    if v.at(to + 2) != "where" || !(to + 3..v.t.len()).any(|i| v.at(i) == x) { return vec![]; }
    let e = v.end(to + 3);
    vec![format!("find functions {x} where {} calls+ {x} and {} {}", v.text(4, to), v.text(to + 3, e), v.text(e, v.t.len() - 1))]
}
