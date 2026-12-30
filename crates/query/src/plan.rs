//! What a query means, before anyone decides how to answer it.
//!
//! Sets of things, conditions on one thing at a time, and rows of several.
//! A condition may speak of any thing named around it, so a set can depend on
//! the row it is asked for: `callers of f` for each `f`.

use crate::relation::Val;
use aperture_model::{Error, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op { Eq, Ne, Lt, Le, Gt, Ge }
impl Op {
    pub fn ok<T: PartialOrd>(self, a: &T, b: &T) -> bool { match self { Op::Eq => a == b, Op::Ne => a != b, Op::Lt => a < b, Op::Le => a <= b, Op::Gt => a > b, Op::Ge => a >= b } }
    pub fn sign(self) -> &'static str { match self { Op::Eq => "=", Op::Ne => "!=", Op::Lt => "<", Op::Le => "<=", Op::Gt => ">", Op::Ge => ">=" } }
    /// The same seen from the other side.
    pub fn turned(self) -> Op { match self { Op::Lt => Op::Gt, Op::Le => Op::Ge, Op::Gt => Op::Lt, Op::Ge => Op::Le, x => x } }
    /// The same, or `None` if one of them is unknown.
    pub fn told(self, a: &Val, b: &Val) -> Option<bool> { if *a == Val::Unknown || *b == Val::Unknown { None } else { Some(self.vals(a, b)) } }
    /// Values of different sorts are different, and neither is the greater.
    fn vals(self, a: &Val, b: &Val) -> bool { if a.kind() == b.kind() { self.ok(a, b) } else { self == Op::Ne } }
}

/// A condition on one column.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Test { Is(Val), Than(Op, Val), /// In this directory, or this very file; empty means anywhere.
    Under(String), /// `*` is any text; with `path`, any but `/`, for which there is `**`.
    Like { glob: String, path: bool } }
impl Test {
    pub fn not(v: Val) -> Test { Test::Than(Op::Ne, v) }
    pub fn at_least(n: i64) -> Test { Test::Than(Op::Ge, Val::Int(n)) }
    /// Is it so? `None` if nobody knows.
    pub fn told(&self, v: &Val) -> Option<bool> { if *v == Val::Unknown || matches!(self, Test::Is(Val::Unknown) | Test::Than(_, Val::Unknown)) { None } else { Some(self.ok(v)) } }
    /// All of these tests together: is it certain, if it can be at all?
    pub fn all(tests: &[(usize, Test)], row: &[Val]) -> Option<bool> { tests.iter().try_fold(true, |s, (i, t)| match t.told(&row[*i]) { Some(true) => Some(s), Some(false) => None, None => Some(false) }) }
    /// Of a value that is known.
    pub fn ok(&self, v: &Val) -> bool {
        match (self, v) {
            (Test::Is(x), _) => x == v,
            (Test::Than(op, x), _) => op.vals(v, x),
            (Test::Under(p), Val::Text(t)) => p.is_empty() || t.strip_prefix(p.as_str()).is_some_and(|r| r.is_empty() || r.starts_with('/') || p.ends_with('/')),
            (Test::Like { glob, path }, Val::Text(t)) => like(glob, t, *path),
            _ => false,
        }
    }
    fn label(&self) -> String {
        let v = |v: &Val| match v { Val::Text(s) => format!("{s:?}"), Val::Int(i) => i.to_string(), Val::Real(r) => r.to_string(), Val::Id(i) => format!("#{i}"), Val::Unknown => "unknown".into() };
        match self { Test::Is(x) => format!("= {}", v(x)), Test::Than(o, x) => format!("{} {}", o.sign(), v(x)), Test::Under(p) => format!("under {p:?}"), Test::Like { glob, .. } => format!("like {glob:?}") }
    }
}
pub fn like(glob: &str, t: &str, path: bool) -> bool {
    let (g, t): (Vec<char>, Vec<char>) = (glob.chars().collect(), t.chars().collect());
    // Which parts of the pattern the text read so far can have reached.
    let mut at = vec![false; g.len() + 1];
    at[0] = true;
    let slide = |at: &mut Vec<bool>, start: bool| for i in 0..g.len() {
        if at[i] && g[i] == '*' { at[i + 1] = true; }
        // `a/**/b` also means `a/b`.
        if path && at[i] && start && g[i..].starts_with(&['*', '*', '/']) { at[i + 3] = true; }
    };
    slide(&mut at, true);
    for c in t {
        let mut next = vec![false; g.len() + 1];
        for i in 0..g.len() {
            if !at[i] { continue; }
            let two = i > 0 && g[i - 1] == '*' || g.get(i + 1) == Some(&'*');
            match g[i] { '*' if !path || c != '/' || two => next[i] = true, '*' => {} '?' if !path || c != '/' => next[i + 1] = true, x if x == c => next[i + 1] = true, _ => {} }
        }
        slide(&mut next, c == '/');
        at = next;
    }
    at[g.len()]
}

/// Where a property is written: in the facts whose column `key` is the thing
/// and that pass `with`, column `col`.
#[derive(Clone, Debug, PartialEq)]
pub struct Source { pub rel: String, pub key: usize, pub col: usize, pub with: Vec<(usize, Val)> }
impl Source { pub fn new(rel: &str, col: usize) -> Self { Source { rel: rel.into(), key: 0, col, with: vec![] } } }

/// A set of things. `rel` names a relation; its first two columns are the
/// ends of a link, and `back` follows it from the second to the first.
#[derive(Clone, Debug, PartialEq)]
pub enum Set {
    /// Column `take` of the facts that pass.
    From { rel: String, tests: Vec<(usize, Test)>, take: usize },
    /// A definition of this plan.
    Name(String),
    /// Just the thing that goes by this name here.
    Var(String),
    Both(Box<Set>, Box<Set>),
    Either(Box<Set>, Box<Set>),
    Except(Box<Set>, Box<Set>),
    /// What one link leads to.
    Step { of: Box<Set>, rel: String, back: bool },
    /// What any number of links lead to without entering `avoid`; with
    /// `start`, also none.
    Reach { of: Box<Set>, rel: String, back: bool, start: bool, avoid: Option<Box<Set>> },
    /// Those with links to at least `least` different things in `within`.
    Linked { set: Box<Set>, rel: String, back: bool, within: Option<Box<Set>>, least: usize },
    /// Those that links lead back to.
    Cycle { set: Box<Set>, rel: String },
    /// Those for which the condition holds; it calls each one `var`.
    Where { set: Box<Set>, var: String, cond: Box<Cond> },
}
#[derive(Clone, Debug, PartialEq)]
pub enum Cond {
    In(String, Box<Set>),
    /// Is there a link from it to one of these?
    Link { var: String, rel: String, back: bool, to: Box<Set> },
    Some(Box<Set>),
    Count(Box<Set>, Op, i64),
    /// Has one of these places a value that passes? No value never does.
    Test { var: String, from: Vec<Source>, test: Test },
    /// The second value counts as this much more, if it is a number.
    Compare((String, Vec<Source>), Op, (String, Vec<Source>), i64),
    Not(Box<Cond>), And(Vec<Cond>), Or(Vec<Cond>),
}
/// A number and so much more; anything else stays as it is.
pub fn plus(v: Val, n: i64) -> Val { match v { Val::Int(i) => Val::Int(i.saturating_add(n)), Val::Real(r) => Val::real(r.get() + n as f64), v => v } }
fn add(out: &mut Vec<String>, more: Vec<String>) { for m in more { if !out.contains(&m) { out.push(m); } } }
impl Set {
    pub fn from(rel: &str, tests: Vec<(usize, Test)>, take: usize) -> Set { Set::From { rel: rel.into(), tests, take } }
    pub fn name(n: &str) -> Set { Set::Name(n.into()) }
    pub fn var(n: &str) -> Set { Set::Var(n.into()) }
    pub fn and(self, o: Set) -> Set { Set::Both(self.into(), o.into()) }
    pub fn or(self, o: Set) -> Set { Set::Either(self.into(), o.into()) }
    pub fn except(self, o: Set) -> Set { Set::Except(self.into(), o.into()) }
    pub fn link(self, rel: &str, back: bool) -> Set { Set::Step { of: self.into(), rel: rel.into(), back } }
    pub fn step(self, rel: &str) -> Set { self.link(rel, false) }
    pub fn step_back(self, rel: &str) -> Set { self.link(rel, true) }
    /// Everything reached, itself included.
    pub fn reach(self, rel: &str) -> Set { self.links(rel, false, true) }
    pub fn links(self, rel: &str, back: bool, start: bool) -> Set { Set::Reach { of: self.into(), rel: rel.into(), back, start, avoid: None } }
    pub fn with(self, least: usize, rel: &str, back: bool, within: Option<Set>) -> Set { Set::Linked { set: self.into(), rel: rel.into(), back, within: within.map(Box::new), least } }
    pub fn on_cycle(self, rel: &str) -> Set { Set::Cycle { set: self.into(), rel: rel.into() } }
    pub fn filter(self, var: &str, cond: Cond) -> Set { Set::Where { set: self.into(), var: var.into(), cond: cond.into() } }
    pub(crate) fn parts(&self) -> Vec<&Set> {
        match self {
            Set::From { .. } | Set::Name(_) | Set::Var(_) => vec![],
            Set::Both(a, b) | Set::Either(a, b) | Set::Except(a, b) => vec![a, b],
            Set::Step { of, .. } => vec![of],
            Set::Reach { of, avoid, .. } => std::iter::once(&**of).chain(avoid.as_deref()).collect(),
            Set::Linked { set, within, .. } => std::iter::once(&**set).chain(within.as_deref()).collect(),
            Set::Cycle { set, .. } => vec![set],
            Set::Where { set, cond, .. } => std::iter::once(&**set).chain(cond.sets()).collect(),
        }
    }
    pub(crate) fn mentions(&self, n: &str) -> bool { matches!(self, Set::Name(x) if x == n) || self.parts().iter().any(|p| p.mentions(n)) }
    /// Names of things around it that it speaks of.
    pub fn free(&self) -> Vec<String> {
        match self {
            Set::Var(v) => vec![v.clone()],
            Set::Where { set, var, cond } => { let mut out = set.free(); add(&mut out, cond.free().into_iter().filter(|v| v != var).collect()); out }
            _ => { let mut out = vec![]; for p in self.parts() { add(&mut out, p.free()); } out }
        }
    }
    /// One line for people.
    pub fn label(&self) -> String {
        let way = |back: &bool| if *back { "←" } else { "→" };
        match self {
            Set::From { rel, tests, .. } => format!("{rel} {}", tests.iter().map(|(_, t)| t.label()).collect::<Vec<_>>().join(", ")).trim_end().into(),
            Set::Name(n) => format!("= {n}"), Set::Var(v) => v.clone(),
            Set::Both(..) => "and".into(), Set::Either(..) => "or".into(), Set::Except(..) => "except".into(),
            Set::Step { rel, back, .. } => format!("{} {rel}", way(back)),
            Set::Reach { rel, back, avoid, .. } => format!("{} {rel}, any number{}", way(back), if avoid.is_some() { ", avoiding" } else { "" }),
            Set::Linked { rel, back, least, .. } => format!("keep if at least {least} {} {rel}", way(back)),
            Set::Cycle { rel, .. } => format!("keep if on a cycle of {rel}"),
            Set::Where { set, cond, .. } => match &**cond { Cond::And(v) if v.len() == 1 => format!("{} {}", set.label(), v[0].label()), Cond::And(_) => format!("{}, where …", set.label()), c => format!("{} {}", set.label(), c.label()) },
        }
    }
}
impl Cond {
    pub(crate) fn sets(&self) -> Vec<&Set> {
        match self {
            Cond::In(_, s) | Cond::Link { to: s, .. } | Cond::Some(s) | Cond::Count(s, ..) => vec![s],
            Cond::Test { .. } | Cond::Compare(..) => vec![],
            Cond::Not(c) => c.sets(),
            Cond::And(v) | Cond::Or(v) => v.iter().flat_map(|c| c.sets()).collect(),
        }
    }
    pub fn free(&self) -> Vec<String> {
        let mut out = vec![];
        match self {
            Cond::In(v, s) | Cond::Link { var: v, to: s, .. } => { out.push(v.clone()); add(&mut out, s.free()); }
            Cond::Some(s) | Cond::Count(s, ..) => out = s.free(),
            Cond::Test { var, .. } => out.push(var.clone()),
            Cond::Compare(a, _, b, _) => { out.push(a.0.clone()); add(&mut out, vec![b.0.clone()]); }
            Cond::Not(c) => out = c.free(),
            Cond::And(v) | Cond::Or(v) => for c in v { add(&mut out, c.free()); },
        }
        out
    }
    pub fn label(&self) -> String {
        let way = |back: &bool| if *back { "←" } else { "→" };
        match self {
            Cond::In(_, s) => format!("in {}", s.label()), Cond::Link { rel, back, to, .. } => format!("{} {rel} {}", way(back), to.label()),
            Cond::Some(s) => format!("some {}", s.label()), Cond::Count(s, o, n) => format!("count({}) {} {n}", s.label(), o.sign()),
            Cond::Test { from, test, .. } => format!("{} {}", from.first().map_or(String::new(), |f| f.with.iter().filter_map(|w| if let Val::Text(t) = &w.1 { Some(t.to_string()) } else { None }).next_back().unwrap_or_else(|| format!("{}.{}", f.rel, f.col))), test.label()),
            Cond::Compare(_, o, ..) => format!("compare {}", o.sign()), Cond::Not(c) => format!("not {}", c.label()), Cond::And(_) => "and".into(), Cond::Or(_) => "or".into(),
        }
    }
}

/// Definitions, each of which may use earlier ones and itself, and rows: each
/// item is a set that may depend on the items before it.
#[derive(Clone, Debug)]
pub struct Plan { pub define: Vec<(String, Set)>, pub find: Vec<(String, Set)>, pub keep: Option<Cond> }
impl Plan {
    pub fn find(find: Set) -> Plan { Plan { define: vec![], find: vec![("it".into(), find)], keep: None } }
    pub fn defining(mut self, name: &str, s: Set) -> Plan { self.define.push((name.into(), s)); self }
    /// A set may be defined through itself only if more of it can never mean
    /// less of it; otherwise it would have no single meaning.
    pub fn check(&self) -> Result<()> {
        // `late` are names whose things are found only while the set grows.
        // What is not there can be asked of the finished sets only, so not of
        // one that depends on such a name.
        fn denied(s: &Set, me: &str, late: &[&str]) -> bool { !s.mentions(me) && !s.free().iter().any(|v| late.contains(&v.as_str())) }
        fn holds(c: &Cond, me: &str, late: &[&str]) -> bool {
            match c {
                Cond::Not(c) => c.sets().iter().all(|s| denied(s, me, late)),
                // Counting what is still growing has no meaning as rules.
                Cond::Count(s, ..) => denied(s, me, late),
                Cond::And(v) | Cond::Or(v) => v.iter().all(|c| holds(c, me, late)),
                _ => c.sets().iter().all(|s| sound(s, me, late)),
            }
        }
        fn sound(s: &Set, me: &str, late: &[&str]) -> bool {
            match s {
                Set::Except(a, b) => sound(a, me, late) && denied(b, me, late),
                Set::Reach { of, avoid, .. } => sound(of, me, late) && avoid.as_ref().is_none_or(|a| denied(a, me, late)),
                Set::Linked { least: 2.., .. } => denied(s, me, late),
                Set::Where { set, var, cond } => {
                    let mut l = late.to_vec();
                    if set.mentions(me) || set.free().iter().any(|v| late.contains(&v.as_str())) { l.push(var); }
                    sound(set, me, late) && holds(cond, me, &l)
                }
                _ => s.parts().iter().all(|p| sound(p, me, late)),
            }
        }
        fn known(s: &Set, names: &[&str]) -> Result<()> {
            if let Set::Name(n) = s && !names.contains(&n.as_str()) { return Err(Error::invalid(format!("`{n}` is not defined before it is used"))); }
            s.parts().into_iter().try_for_each(|p| known(p, names))
        }
        // One name must not mean two things at once.
        fn apart<'a>(s: &'a Set, seen: &mut Vec<&'a str>) -> Result<()> {
            let n = seen.len();
            if let Set::Where { var, set, cond } = s {
                apart(set, seen)?;
                if seen.contains(&var.as_str()) { return Err(Error::invalid(format!("`{var}` already names something here"))); }
                seen.push(var);
                for c in cond.sets() { apart(c, seen)?; }
            } else { for p in s.parts() { apart(p, seen)?; } }
            seen.truncate(n);
            Ok(())
        }
        let loose = |v: Vec<String>, vars: &[&str]| v.into_iter().find(|v| !vars.contains(&v.as_str())).map_or(Ok(()), |v| Err(Error::invalid(format!("nothing is called `{v}` here"))));
        let mut names: Vec<&str> = vec![];
        for (n, s) in &self.define {
            if names.contains(&n.as_str()) { return Err(Error::invalid(format!("`{n}` is defined twice"))); }
            names.push(n);
            known(s, &names)?;
            loose(s.free(), &[])?;
            apart(s, &mut vec![])?;
            if s.mentions(n) && !sound(s, n, &[]) { return Err(Error::invalid(format!("`{n}` is defined by what is not in it, or by how many are"))); }
        }
        let mut vars: Vec<&str> = vec![];
        for (n, s) in &self.find {
            known(s, &names)?;
            loose(s.free(), &vars)?;
            apart(s, &mut vars)?;
            if vars.contains(&n.as_str()) { return Err(Error::invalid(format!("`{n}` already names something here"))); }
            vars.push(n);
        }
        if vars.is_empty() { return Err(Error::invalid("nothing to find")); }
        if let Some(c) = &self.keep {
            loose(c.free(), &vars)?;
            for s in c.sets() { known(s, &names)?; apart(s, &mut vars)?; }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Both ways to answer share these, so comparing them proves nothing here.
    #[test]
    fn conditions_mean_what_they_say() {
        let t = |x: Test, v: Val| x.ok(&v);
        let under = |p: &str, v: &str| t(Test::Under(p.into()), Val::text(v));
        assert!(under("", "a/b") && under("a", "a/b") && under("a/", "a/b") && under("a/b", "a/b") && under("a/b/c.ts", "a/b/c.ts"));
        assert!(!under("a", "ab/c") && !under("a/b", "a") && !under("b", "a/b"));
        assert!(t(Test::at_least(3), Val::Int(3)) && !t(Test::at_least(3), Val::Int(2)) && !t(Test::at_least(3), Val::text("9")));
        assert!(t(Test::not(Val::Int(1)), Val::Int(0)) && !t(Test::Is(Val::Int(1)), Val::Int(0)));
        for (g, x, yes) in [("get*", "getAll", true), ("get*", "forget", false), ("*TODO*", "a TODO b", true), ("*", "", true), ("a?c", "abc", true), ("a?c", "ac", false), ("*a*b", "xaab", true), ("a/*", "a/b/c", true)] { assert_eq!(like(g, x, false), yes, "{g} {x}"); }
        for (g, x, yes) in [("src/*.ts", "src/a.ts", true), ("src/*.ts", "src/b/a.ts", false), ("src/**/*.ts", "src/a.ts", true), ("src/**/*.ts", "src/b/c/a.ts", true), ("**/a.ts", "a.ts", true), ("**/a.ts", "x/a.ts", true), ("**/a.ts", "xa.ts", false), ("src/**", "src/a/b", true), ("src/**", "srcs/a", false)] { assert_eq!(like(g, x, true), yes, "{g} {x}"); }
    }
}
/// How a path was found, to show it.
#[derive(Clone, Debug)]
pub struct Way { pub rel: String, pub rests: bool, pub from: Set, pub avoid: Option<Set>, /// Where its steps stand and what the thing at its end takes, if they
    /// differ from it.
    pub end: Option<(&'static str, &'static str)>, /// See `Steps`.
    pub guess: Option<&'static str> }
