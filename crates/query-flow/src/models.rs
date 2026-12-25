//! What calls of code outside the project do with what they are given. Each
//! language brings a list, a project can add to it under `[models]` in
//! `aperture.toml`; both are lines such as
//!
//! ```text
//! $S.trim(): $S -> result
//! $L.push($$$X): $X -> $L[]
//! $L.map($F): $L[] -> $F(1), $F() -> result[]
//! path.join($$$X): $X -> result
//! ```
//!
//! With `=>` the same value goes on, not one made of it: `$S.clone(): $S =>
//! result`. That matters where it is a key.
//!
//! `$S.name` is a method of anything, `path.join` what is imported as such or
//! known everywhere. `$X[]` is every part of `$X`, `$X[$K]` the one named by
//! the argument `$K`, `$X[1]` the one of that number, `result[#]` that of the number of the argument, `$X[?]` one of which nobody knows if it is the one in
//! question, `$X[**]` all that is in it at any depth, `$X[#]` what has a
//! number in it, or all of it where nothing has: a list or an optional value.
//! `pairs $L` is a list of names and values, each value under its name; `$F(1)` is the first
//! parameter of the function `$F` and `$F()` what it gives back. What
//! a call is given goes nowhere else: `$_` marks a parameter that goes nowhere,
//! `none` says so of all. `none -> $X` says that what was in `$X` before is
//! gone, as in `$M.set($K, $V): none -> $M[$K], $V -> $M[$K]`. `$F($$$X) -> result` says that the result is the
//! function `$F` which has `$X` already, `$T.$F($$$X) -> result` that it also
//! has `$T` as its object. A later line for the same call replaces an
//! earlier one.

use rustc_hash::FxHashMap;

#[derive(Clone, Debug, PartialEq)]
pub enum End { Result, /// The object itself is 0, then come the parameters.
    Given(usize), Enters(usize, u32), Returns(usize) }
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Of { /// So many levels in, and if it is every part there.
    Parts(u8, bool), Everything, /// The part that this argument names.
    Key(usize), /// So many levels in, the last one of this number.
    At(u8, u32), /// The part with the number of the argument; of a list, any.
    Number, /// The second of each two, under the name that the first one is.
    Pairs }
#[derive(Clone, Debug, PartialEq)]
pub struct Flow { pub from: End, pub take: Of, pub to: End, pub put: Of, /// It is the same value.
    pub same: bool }
#[derive(Clone, Debug, PartialEq)]
pub struct Model { /// Without the object, if it is a method.
    pub path: String, pub method: bool,
    /// Names of the object and parameters; empty for `$_`.
    names: Vec<String>, /// The last one takes all that are left.
    rest: bool, pub flows: Vec<Flow>, /// What loses what was in it.
    pub gone: Vec<(usize, Of)>,
    /// The function that comes back with its first arguments, and the object
    /// that it is given.
    pub binds: Option<(usize, Option<usize>)> }
impl Model {
    /// Which end the argument in this position is; none if the call was not
    /// known to take so many.
    pub fn given(&self, i: usize) -> Option<usize> {
        let last = self.names.len() - 1;
        if i < last { Some(i + 1) } else { self.rest.then_some(last) }
    }
}
fn end(t: &str, names: &[String]) -> Result<(End, Of), String> {
    let (mut t, mut take) = (t.trim(), Of::Parts(0, true));
    if let Some(r) = t.strip_prefix("pairs ") { (t, take) = (r.trim(), Of::Pairs); }
    if let Some(r) = t.strip_suffix("[#]") { (t, take) = (r, Of::Number); }
    if let Some(r) = t.strip_suffix("[**]") { (t, take) = (r, Of::Everything); }
    if let Some(r) = t.strip_suffix(']') && let Some((r, k)) = r.rsplit_once("[$") { let k = names.iter().position(|n| n == k).ok_or_else(|| format!("`${k}` is not something the call is given"))?; (t, take) = (r, Of::Key(k)); }
    if let Some((r, n)) = t.strip_suffix(']').and_then(|r| r.rsplit_once('[')) && let Ok(n) = n.parse::<u32>() { let Some(before) = r.strip_suffix("[]") else { return Err("a number is only told of what is in a list: `result[][1]`".into()) }; (t, take) = (before, Of::At(2, n)); }
    while let Some((r, all)) = t.strip_suffix("[]").map(|r| (r, true)).or(t.strip_suffix("[?]").map(|r| (r, false))) { let Of::Parts(n, every) = take else { return Err("nothing can come between `[]` and this".into()) }; (t, take) = (r, Of::Parts(n + 1, every && all)); }
    if t == "result" { return Ok((End::Result, take)); }
    let (name, call) = t.split_once('(').map_or((t, None), |(n, c)| (n, Some(c)));
    let i = name.strip_prefix('$').and_then(|n| names.iter().position(|x| x == n && !n.is_empty())).ok_or_else(|| format!("`{t}` is neither `result` nor something the call is given"))?;
    Ok((match call {
        None => End::Given(i),
        Some(")") => End::Returns(i),
        Some(n) => End::Enters(i, n.strip_suffix(')').and_then(|n| n.parse().ok()).filter(|n| *n > 0).ok_or_else(|| format!("`{t}` should be `${name}(1)`, a parameter by its number"))?),
    }, take))
}
fn line(l: &str) -> Result<Model, String> {
    let (call, flows) = l.split_once("):").ok_or("this should be `CALL(…): FROM -> TO`")?;
    let (callee, given) = call.split_once('(').ok_or("this should be `CALL(…): FROM -> TO`")?;
    let hole = |t: &str| { let n = t.trim().trim_start_matches('$'); if n == "_" { String::new() } else { n.to_string() } };
    let callee = callee.trim().replace("::", ".");
    let (object, path, method) = match callee.strip_prefix('$') { Some(c) => { let (o, p) = c.split_once('.').ok_or("a method needs an object, as in `$S.trim()`")?; (hole(o), p.to_string(), true) } None => (String::new(), callee, false) };
    let (mut names, mut rest) = (vec![object], false);
    for p in given.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        if rest { return Err("nothing can come after `$$$`".into()); }
        if !p.starts_with('$') { return Err(format!("`{p}` should be a name, as in `$X`")); }
        rest = p.starts_with("$$$");
        names.push(hole(p));
    }
    if let Some(call) = flows.trim().strip_suffix("-> result").and_then(|c| c.trim().strip_suffix(')')) && let Some((f, x)) = call.split_once("($$$") {
        let find = |t: &str| names.iter().position(|n| !n.is_empty() && t.strip_prefix('$') == Some(n)).ok_or_else(|| format!("`{t}` is not something the call is given"));
        if !rest || names.last().is_none_or(|n| n != x) { return Err(format!("`$$${x}` should be the last that the call is given")); }
        let binds = match f.split_once('.') { Some((o, f)) => (find(f)?, Some(find(o)?)), None => (find(f)?, None) };
        return Ok(Model { path, method, names, rest, flows: vec![], gone: vec![], binds: Some(binds) });
    }
    let mut gone = vec![];
    let flows = if flows.trim() == "none" { vec![] } else { flows.split(", ").filter_map(|f| {
        let to = f.trim().strip_prefix("none")?.trim_start().strip_prefix("->")?;
        Some(match end(to, &names) { Ok((End::Given(i), of @ (Of::Parts(0, _) | Of::Key(_)))) => { gone.push((i, of)); return None; } Ok(_) => Err(format!("`{}`: only something that the call is given, or `[$K]` of it, can lose what it had", f.trim())), Err(e) => Err(e) })
    }).chain(flows.split(", ").filter(|f| !f.trim().starts_with("none")).map(|f| {
        let ((a, b), same) = f.split_once("=>").map(|x| (x, true)).or(f.split_once("->").map(|x| (x, false))).ok_or_else(|| format!("`{}` should be `FROM -> TO`, or `none`", f.trim()))?;
        let ((from, take), (to, put)) = (end(a, &names)?, end(b, &names)?);
        if matches!(put, Of::Everything | Of::Pairs | Of::Parts(_, false)) { return Err("a value goes to `[]` or `[$K]`".to_string()); }
        if matches!(take, Of::At(..)) { return Err("`[1]` is where something goes".to_string()); }
        if put == Of::Number && !matches!(from, End::Given(_)) { return Err("only an argument goes to `[#]`".to_string()); }
        if take == Of::Pairs && (!matches!(from, End::Given(_)) || to != End::Result || put != Of::Parts(0, true)) { return Err("`pairs` is for `pairs $X -> result`".to_string()); }
        if matches!(from, End::Result | End::Enters(..)) || matches!(to, End::Returns(_)) { return Err(format!("`{}` goes the wrong way", f.trim())); }
        Ok(Flow { from, take, to, put, same })
    })).collect::<Result<_, String>>()? };
    Ok(Model { path, method, names, rest, flows, gone, binds: None })
}

pub fn last(path: &str) -> &str { path.rsplit('.').next().unwrap_or(path) }

/// All models of a language, by the last name of what is called.
#[derive(Default)]
pub struct Models { by: FxHashMap<String, Vec<Model>> }
impl Models {
    /// Adds a list; what is wrong with it comes back by line.
    pub fn read(&mut self, text: &str) -> Vec<String> {
        let mut bad = vec![];
        for (i, l) in text.lines().enumerate().map(|(i, l)| (i + 1, l.trim())).filter(|l| !l.1.is_empty() && !l.1.starts_with('#')) {
            match line(l) {
                Ok(m) => { let v = self.by.entry(last(&m.path).into()).or_default(); v.retain(|o| (&o.path, o.method) != (&m.path, m.method)); v.push(m); }
                Err(e) => bad.push(format!("line {i}, `{l}`: {e}")),
            }
        }
        bad
    }
    /// `whole` is what is called with its imports looked up, if it has no
    /// object of its own.
    pub fn find(&self, name: &str, whole: Option<&str>, method: bool) -> Option<&Model> {
        let all = |n: &str| self.by.get(n).into_iter().flatten();
        whole.and_then(|w| all(last(w)).find(|m| !m.method && m.path == w)).or_else(|| all(name).find(|m| method && m.method))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lines_are_read() {
        let mut m = Models::default();
        assert!(m.read("# lists\n$L.push($$$X): $X -> $L[]\nos.path.join($$$X): $X -> result\n$L.map($F, $_): $L[] -> $F(1), $F() -> result[]\n").is_empty());
        let push = m.find("push", None, true).unwrap();
        assert_eq!((push.given(0), push.given(5), &push.flows[0]), (Some(1), Some(1), &Flow { from: End::Given(1), take: Of::Parts(0, true), to: End::Given(0), put: Of::Parts(1, true), same: false }));
        let map = m.find("map", None, true).unwrap();
        assert_eq!((map.given(0), map.given(1), map.given(2)), (Some(1), Some(2), None));
        assert_eq!(map.flows[0].to, End::Enters(1, 1));
        assert!(m.read("$M.set($K, $V): $V -> $M[$K]").is_empty());
        assert_eq!(m.find("set", None, true).unwrap().flows[0].put, Of::Key(1));
        assert!(m.find("join", Some("os.path.join"), true).is_some() && m.find("join", Some("x.join"), true).is_none() && m.find("push", None, false).is_none());
        assert!(m.read("f.partial($F, $$$X): $F($$$X) -> result\n$F.bind($T, $$$X): $T.$F($$$X) -> result").is_empty());
        assert_eq!((m.find("partial", Some("f.partial"), true).unwrap().binds, m.find("bind", None, true).unwrap().binds), (Some((1, None)), Some((0, Some(1)))));
        // What was there before, and where each argument goes.
        assert!(m.read("$M.put($K, $V): none -> $M[$K], $V -> $M[$K]\n$M.wipe(): none -> $M\nall($$$X): $X -> result[#]").is_empty());
        let put = m.find("put", None, true).unwrap();
        assert_eq!((&put.gone[..], put.flows.len()), (&[(0, Of::Key(1))][..], 1));
        assert_eq!((&m.find("wipe", None, true).unwrap().gone[..], m.find("all", Some("all"), false).unwrap().flows[0].put), (&[(0, Of::Parts(0, true))][..], Of::Number));
        assert!(m.read("$S.clone(): $S => result").is_empty() && m.find("clone", None, true).unwrap().flows[0].same);
        // A project's own line comes later and counts.
        assert!(m.read("$L.push($X): none").is_empty());
        assert!(m.find("push", None, true).unwrap().flows.is_empty());
    }
    #[test]
    fn mistakes_are_told_by_line() {
        let bad = Models::default().read("trim: $S -> result\n$S.trim(): $T -> result\nf($X): result -> $X\nf($X) $X\nf($X): $X\nf($F): $F(0) -> result\nf(x): none\nf($F, $X): $F($$$X) -> result\nf($F, $$$X): $G($$$X) -> result\nf($X): none -> result\nf($X): $X() -> result[#]\nf($X): pairs $X -> $X\n");
        assert_eq!(bad.len(), 12, "{bad:#?}");
        assert!(bad[1].contains("`$T` is neither"), "{}", bad[1]);
    }
}
