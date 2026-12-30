//! Plain logic rules and the most literal way to run them. Slow on purpose:
//! this is what the fast operations are compared with.

use crate::plan::{Cond, Op, Plan, Set, Source, Test, plus};
use crate::relation::{Database, Val};
use aperture_model::{Error, Result, strongly_connected};
use rustc_hash::FxHashMap;
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Term { Var(u8), Const(Val), Any }
/// `of(args)`; `base` if a module supplies it and not a rule.
#[derive(Clone, Debug)]
pub struct Atom { pub of: String, pub base: bool, pub args: Vec<Term> }
#[derive(Clone, Debug)]
pub enum Lit { Is(Atom), Not(Atom), Test(Term, Test), Compare(Term, Op, Term, i64), /// `of(group, _)` holds for so many different things.
    AtLeast { of: String, group: Vec<Term>, least: usize },
    /// Only which things matter: it claims nothing, so it need not be sure.
    About(Atom),
    /// One of these can be met, or with `not` none can.
    Any { not: bool, of: Vec<Vec<Lit>> } }
#[derive(Clone, Debug)]
pub struct Rule { pub head: String, pub args: Vec<Term>, pub body: Vec<Lit> }
#[derive(Clone, Debug)]
pub struct Program { pub rules: Vec<Rule> }

/// Facts that rules made, with their certainty.
#[derive(Default)]
struct Table { rows: FxHashMap<Vec<Val>, bool>, first: FxHashMap<Val, Vec<Vec<Val>>> }
impl Table {
    /// Was it new, or is it certain only now?
    fn add(&mut self, row: Vec<Val>, sure: bool) -> bool {
        match self.rows.get_mut(&row) {
            Some(s) => { let up = sure && !*s; *s |= sure; up }
            None => { self.first.entry(row[0].clone()).or_default().push(row.clone()); self.rows.insert(row, sure); true }
        }
    }
}
type Tables = FxHashMap<String, Table>;
const VARS: usize = 64;
type Bound = [Option<Val>; VARS];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode { /// Run every rule until nothing changes.
    Naive, /// The usual improvement: rules run again only on what is new.
    New }

impl Program {
    pub fn run(&self, db: &Database, mode: Mode) -> Result<Vec<(Vec<u32>, bool)>> {
        let mut names: Vec<&str> = self.rules.iter().map(|r| r.head.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        let id = |n: &str| names.binary_search(&n).map_err(|_| Error::invalid(format!("no rule makes `{n}`")));
        let mut uses = vec![vec![]; names.len()];
        for r in &self.rules { for l in &r.body { for n in l.derived() { uses[id(&r.head)?].push(id(n)? as u32); } } }
        let mut t: Tables = names.iter().map(|n| (n.to_string(), Table::default())).collect();
        // What others need comes first.
        for group in strongly_connected(&uses) {
            let here: Vec<&str> = group.iter().map(|i| names[*i as usize]).collect();
            let rules: Vec<&Rule> = self.rules.iter().filter(|r| here.contains(&r.head.as_str())).collect();
            let again = |r: &Rule| -> Vec<usize> { (0..r.body.len()).filter(|i| r.body[*i].derived().iter().any(|n| here.contains(n))).collect() };
            if let Some(r) = rules.iter().find(|r| r.body.iter().any(|l| l.denied().iter().any(|n| here.contains(n)))) { return Err(Error::invalid(format!("`{}` depends on its own absence", r.head))); }
            let mut new = Tables::default();
            for r in &rules { for (row, sure) in r.make(db, &t, None)? { if t.get_mut(&r.head).unwrap().add(row.clone(), sure) { new.entry(r.head.clone()).or_default().add(row, sure); } } }
            while !new.is_empty() {
                let mut next = Tables::default();
                for r in &rules {
                    let made = match mode {
                        Mode::Naive => r.make(db, &t, None)?,
                        Mode::New if again(r).iter().any(|i| matches!(r.body[*i], Lit::Any { .. })) => r.make(db, &t, None)?,
                        Mode::New => { let mut v = vec![]; for i in again(r) { if let Some(d) = new.get(r.body[i].derived()[0]) { v.extend(r.make(db, &t, Some((i, d)))?); } } v }
                    };
                    for (row, sure) in made { if t.get_mut(&r.head).unwrap().add(row.clone(), sure) { next.entry(r.head.clone()).or_default().add(row, sure); } }
                }
                new = next;
            }
        }
        let mut out = vec![];
        for (row, sure) in &t["answer"].rows { out.push((row.iter().map(|v| v.id().ok_or_else(|| Error::invalid("the answer is not a set of things"))).collect::<Result<_>>()?, *sure)); }
        out.sort_unstable();
        Ok(out)
    }
}
impl Lit {
    /// The rules it needs.
    fn derived(&self) -> Vec<&str> { match self { Lit::Is(a) | Lit::Not(a) | Lit::About(a) if !a.base => vec![&a.of], Lit::AtLeast { of, .. } => vec![of], Lit::Any { of, .. } => of.iter().flatten().flat_map(|l| l.derived()).collect(), _ => vec![] } }
    /// Those whose absence it needs, so that they must be complete.
    fn denied(&self) -> Vec<&str> { match self { Lit::Not(_) | Lit::AtLeast { .. } | Lit::Any { not: true, .. } => self.derived(), Lit::Any { of, .. } => of.iter().flatten().flat_map(|l| l.denied()).collect(), _ => vec![] } }
}
fn value(t: &Term, b: &Bound) -> Option<Val> { match t { Term::Var(v) => b[*v as usize].clone(), Term::Const(c) => Some(c.clone()), Term::Any => None } }
impl Rule {
    /// All that this rule derives now; with `only`, just what follows from
    /// taking that part of the body from the given facts.
    fn make(&self, db: &Database, t: &Tables, only: Option<(usize, &Table)>) -> Result<Vec<(Vec<Val>, bool)>> {
        let mut out = vec![];
        self.go(0, &mut [const { None }; VARS], true, db, t, only, &mut out)?;
        Ok(out)
    }
    #[allow(clippy::too_many_arguments)]
    fn go(&self, i: usize, b: &mut Bound, sure: bool, db: &Database, t: &Tables, only: Option<(usize, &Table)>, out: &mut Vec<(Vec<Val>, bool)>) -> Result<()> {
        let Some(l) = self.body.get(i) else {
            out.push((self.args.iter().map(|a| value(a, b).expect("bound")).collect(), sure));
            return Ok(());
        };
        match l {
            Lit::Compare(x, op, y, n) => if let (Some(x), Some(y)) = (value(x, b), value(y, b)) { let is = op.told(&x, &plus(y, *n)); if is != Some(false) { self.go(i + 1, b, sure && is.is_some(), db, t, only, out)?; } },
            Lit::Test(v, x) => if let Some(v) = value(v, b) { let is = x.told(&v); if is != Some(false) { self.go(i + 1, b, sure && is.is_some(), db, t, only, out)?; } },
            Lit::Not(a) => {
                let row: Vec<Val> = a.args.iter().map(|x| value(x, b).expect("bound")).collect();
                // Absent is certain only if it is not even possible.
                match t[&a.of].rows.get(&row) { Some(true) => {} there => self.go(i + 1, b, sure && there.is_none(), db, t, only, out)? }
            }
            Lit::AtLeast { of, group, least } => {
                let (mut yes, mut may) = (0, 0);
                let key: Vec<Val> = group.iter().map(|g| value(g, b).expect("bound")).collect();
                let mut count = |r: &Vec<Val>, s: bool| if r.starts_with(&key) { may += 1; yes += s as usize; };
                match key.first() { Some(k) => for r in t[of].first.get(k).into_iter().flatten() { count(r, t[of].rows[r]); }, None => for (r, s) in &t[of].rows { count(r, *s); } }
                if may >= *least { self.go(i + 1, b, sure && yes >= *least, db, t, only, out)?; }
            }
            Lit::Any { not, of } => {
                let (mut yes, mut may) = (false, false);
                for body in of { let mut met = vec![]; Rule { head: String::new(), args: vec![], body: body.clone() }.go(0, b, true, db, t, None, &mut met)?; may |= !met.is_empty(); yes |= met.iter().any(|m| m.1); }
                if *not { (yes, may) = (!may, !yes); }
                if may { self.go(i + 1, b, sure && yes, db, t, only, out)?; }
            }
            Lit::Is(a) | Lit::About(a) => {
                let claims = matches!(l, Lit::Is(_));
                let known: Vec<Option<Val>> = a.args.iter().map(|x| value(x, b)).collect();
                let mut rows: Vec<(Vec<Val>, bool)> = vec![];
                if a.base { db.lookup(&a.of, &known, &[], &mut |r, s| rows.push((r.to_vec(), s)))?; } else {
                    let from = match only { Some((j, d)) if j == i => d, _ => &t[&a.of] };
                    let fits = |r: &Vec<Val>| known.iter().zip(r).all(|(k, v)| k.as_ref().is_none_or(|k| k == v));
                    // The certainty is always the latest one.
                    let s = |r: &Vec<Val>| t[&a.of].rows.get(r).copied().unwrap_or(false);
                    match &known[0] {
                        Some(k) => rows.extend(from.first.get(k).into_iter().flatten().filter(|r| fits(r)).map(|r| (r.clone(), s(r)))),
                        None => rows.extend(from.rows.keys().filter(|r| fits(r)).map(|r| (r.clone(), s(r)))),
                    }
                }
                for (r, s) in rows {
                    let old = b.clone();
                    // The same variable twice must be the same thing.
                    if a.args.iter().zip(&r).all(|(x, v)| if let Term::Var(n) = x { let slot = &mut b[*n as usize]; if slot.is_none() { *slot = Some(v.clone()); } slot.as_ref() == Some(v) } else { true }) { self.go(i + 1, b, sure && (s || !claims), db, t, only, out)?; }
                    *b = old;
                }
            }
        }
        Ok(())
    }
}

impl fmt::Display for Term {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { match self { Term::Var(v) if *v < 26 => write!(f, "{}", (b'A' + v) as char), Term::Var(v) => write!(f, "V{v}"), Term::Const(Val::Unknown) => write!(f, "unknown"), Term::Const(Val::Text(s)) => write!(f, "{s:?}"), Term::Const(Val::Id(i)) => write!(f, "#{i}"), Term::Const(Val::Real(r)) => write!(f, "{r}"), Term::Const(Val::Int(i)) => write!(f, "{i}"), Term::Any => write!(f, "_") } }
}
impl fmt::Display for Atom {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, "{}({})", self.of.replace(' ', "_"), self.args.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(", ")) }
}
impl fmt::Display for Program {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        for r in &self.rules {
            fn say(l: &Lit) -> String { match l { Lit::About(a) => format!("about {a}"), Lit::Any { not, of } => format!("{}({})", if *not { "not " } else { "" }, of.iter().map(|b| b.iter().map(say).collect::<Vec<_>>().join(", ")).collect::<Vec<_>>().join("; ")), Lit::Is(a) => a.to_string(), Lit::Not(a) => format!("not {a}"), Lit::Test(v, t) => format!("{v} {t:?}"), Lit::Compare(a, o, b, n) => format!("{a} {} {b}{}", o.sign(), if *n == 0 { String::new() } else { format!(" + {n}") }), Lit::AtLeast { of, group, least } => format!("count {}({}_) >= {least}", of.replace(' ', "_"), group.iter().map(|g| format!("{g}, ")).collect::<String>()) } }
            let body: Vec<String> = r.body.iter().map(say).collect();
            writeln!(f, "{} :- {}.", Atom { of: r.head.clone(), base: false, args: r.args.clone() }, body.join(", "))?;
        }
        Ok(())
    }
}

/// The names around a set, and a rule that holds for every way to give them
/// a meaning that matters.
#[derive(Clone, Copy)]
struct Around<'a> { rule: &'a str, vars: &'a [String] }
/// The variables of one rule: names first, then as many others as needed.
struct Vars { names: Vec<String>, next: u8 }
impl Vars {
    fn new(around: Around) -> Vars { Vars { names: around.vars.to_vec(), next: around.vars.len() as u8 } }
    fn of(&self, n: &str) -> Term { self.names.iter().position(|x| x == n).map_or(Term::Any, |i| Term::Var(i as u8)) }
    fn all(&self, v: &[String]) -> Vec<Term> { v.iter().map(|v| self.of(v)).collect() }
    fn fresh(&mut self) -> Term { self.next += 1; assert!((self.next as usize) <= VARS, "too many variables in one rule"); Term::Var(self.next - 1) }
}
struct Lower<'a> { out: Vec<Rule>, next: u32, columns: &'a dyn Fn(&str) -> Result<usize> }
fn is(of: &str, args: Vec<Term>) -> Lit { Lit::Is(Atom { of: of.into(), base: false, args }) }
fn sure(l: Vec<Lit>) -> Vec<Lit> { l.into_iter().map(|l| if let Lit::About(a) = l { Lit::Is(a) } else { l }).collect() }
impl Plan {
    /// The same as plain rules. This is what a plan means.
    pub fn rules(&self, columns: &dyn Fn(&str) -> Result<usize>) -> Result<Program> {
        self.check()?;
        let mut m = Lower { out: vec![], next: 0, columns };
        let nothing = Around { rule: "", vars: &[] };
        for (n, s) in &self.define {
            let p = m.set(s, nothing)?;
            m.out.push(Rule { head: format!("def {n}"), args: vec![Term::Var(0)], body: vec![is(&p, vec![Term::Var(0)])] });
        }
        let (mut rule, mut vars): (String, Vec<String>) = Default::default();
        for (n, s) in &self.find {
            let around = Around { rule: &rule, vars: &vars };
            let p = m.set(s, around)?;
            let mut v = Vars::new(around);
            let x = v.fresh();
            let mut args = v.all(&vars);
            let mut body = sure(around.lit(&v));
            body.push(is(&p, [x.clone()].into_iter().chain(v.all(&s.free())).collect()));
            args.push(x);
            let head = m.name("rows");
            m.out.push(Rule { head: head.clone(), args, body });
            rule = head;
            vars.push(n.clone());
        }
        let around = Around { rule: &rule, vars: &vars };
        let mut v = Vars::new(around);
        let mut body = sure(around.lit(&v));
        if let Some(c) = &self.keep { body.extend(m.cond(c, around, &mut v)?); }
        m.out.push(Rule { head: "answer".into(), args: v.all(&vars), body });
        Ok(Program { rules: m.out })
    }
}
impl Around<'_> { fn lit(&self, v: &Vars) -> Vec<Lit> { if self.vars.is_empty() { vec![] } else { vec![Lit::About(Atom { of: self.rule.into(), base: false, args: v.all(self.vars) })] } } }
impl Lower<'_> {
    fn name(&mut self, what: &str) -> String { self.next += 1; format!("{what}{}", self.next) }
    fn link(&self, rel: &str, back: bool, a: Term, b: Term) -> Result<Lit> {
        let n = (self.columns)(rel)?;
        if n < 2 { return Err(Error::invalid(format!("`{rel}` does not link two things"))); }
        let (a, b) = if back { (b, a) } else { (a, b) };
        Ok(Lit::Is(Atom { of: rel.into(), base: true, args: [a, b].into_iter().chain((2..n).map(|_| Term::Any)).collect() }))
    }
    /// A rule `me(x, names that s speaks of)`, which holds for what is in `s`.
    fn set(&mut self, s: &Set, around: Around) -> Result<String> {
        if let Set::Name(n) = s { return Ok(format!("def {n}")); }
        let (me, free) = (self.name("s"), s.free());
        // Args are given as variables; what the body leaves open is taken
        // from the rule around.
        let ready = |out: &mut Vec<Rule>, head: &str, args: Vec<Term>, v: &Vars, body: Vec<Lit>| {
            let bound = |t: &Term| body.iter().any(|l| matches!(l, Lit::Is(a) | Lit::About(a) if a.args.contains(t)));
            let open = args.iter().chain(body.iter().flat_map(|l| if let Lit::Not(a) = l { a.args.as_slice() } else { &[] })).any(|t| matches!(t, Term::Var(_)) && !bound(t));
            let body = if open { around.lit(v).into_iter().chain(body).collect() } else { body };
            out.push(Rule { head: head.into(), args, body });
        };
        let mut v = Vars::new(around);
        let (x, y) = (v.fresh(), v.fresh());
        let own = v.all(&free);
        let with = |t: &Term, more: &[Term]| -> Vec<Term> { [t.clone()].into_iter().chain(more.iter().cloned()).collect() };
        macro_rules! part { ($s:expr, $t:expr) => {{ let p = self.set($s, around)?; is(&p, with($t, &v.all(&$s.free()))) }}; }
        match s {
            Set::Name(_) => unreachable!(),
            Set::Var(n) => { let t = v.of(n); self.out.push(Rule { head: me.clone(), args: vec![t.clone(), t], body: around.lit(&v) }); }
            Set::From { rel, tests, take } => {
                let n = (self.columns)(rel)?;
                if *take >= n || tests.iter().any(|t| t.0 >= n) { return Err(Error::invalid(format!("`{rel}` has only {n} columns"))); }
                let cols: Vec<Term> = (0..n).map(|i| if i == *take { x.clone() } else { v.fresh() }).collect();
                let sure = |i: usize| tests.iter().find_map(|t| if t.0 == i && i != *take && let Test::Is(v) = &t.1 { Some(v.clone()) } else { None });
                let mut body = vec![Lit::Is(Atom { of: rel.clone(), base: true, args: (0..n).map(|i| sure(i).map_or(cols[i].clone(), Term::Const)).collect() })];
                body.extend(tests.iter().map(|(i, t)| Lit::Test(sure(*i).map_or(cols[*i].clone(), Term::Const), t.clone())));
                self.out.push(Rule { head: me.clone(), args: vec![x], body });
            }
            Set::Both(a, b) => { let body = vec![part!(a, &x), part!(b, &x)]; ready(&mut self.out, &me, with(&x, &own), &v, body); }
            Set::Either(a, b) => for p in [a, b] { let body = vec![part!(p, &x)]; ready(&mut self.out, &me, with(&x, &own), &v, body); },
            Set::Except(a, b) => {
                let a = part!(a, &x);
                let Lit::Is(b) = part!(b, &x) else { unreachable!() };
                ready(&mut self.out, &me, with(&x, &own), &v, vec![a, Lit::Not(b)]);
            }
            Set::Step { of, rel, back } => { let body = vec![part!(of, &x), self.link(rel, *back, x.clone(), y.clone())?]; ready(&mut self.out, &me, with(&y, &own), &v, body); }
            Set::Reach { of, rel, back, start, avoid } => {
                let from = part!(of, &x);
                let mut tail = vec![self.link(rel, *back, x.clone(), y.clone())?];
                if let Some(a) = avoid { let Lit::Is(a) = part!(a, &y) else { unreachable!() }; tail.push(Lit::Not(a)); }
                if *start { ready(&mut self.out, &me, with(&x, &own), &v, vec![from.clone()]); }
                ready(&mut self.out, &me, with(&y, &own), &v, [from].into_iter().chain(tail.clone()).collect());
                ready(&mut self.out, &me, with(&y, &own), &v, [is(&me, with(&x, &own))].into_iter().chain(tail).collect());
            }
            Set::Linked { set, rel, back, within, least } => {
                if *least == 0 { return Err(Error::invalid("at least 0 is always true")); }
                let from = part!(set, &x);
                let mut body = vec![from.clone(), self.link(rel, *back, x.clone(), y.clone())?];
                if let Some(w) = within { body.push(part!(w, &y)); }
                if *least == 1 { ready(&mut self.out, &me, with(&x, &own), &v, body); } else {
                    let links = format!("{me} links");
                    let group = with(&x, &own);
                    ready(&mut self.out, &links, group.iter().cloned().chain([y]).collect(), &v, body);
                    ready(&mut self.out, &me, group.clone(), &v, vec![from, Lit::AtLeast { of: links, group, least: *least }]);
                    // `from` may not bind every name that `within` speaks of.
                    if set.free().len() < free.len() && let Some(r) = self.out.last_mut() && !matches!(&r.body[0], Lit::About(a) if a.of == around.rule) { r.body.splice(0..0, around.lit(&v)); }
                }
            }
            Set::Cycle { set, rel } => {
                let walk = format!("{me} walk");
                let z = v.fresh();
                let more = |a: &Term, b: &Term| -> Vec<Term> { [a.clone(), b.clone()].into_iter().chain(own.iter().cloned()).collect() };
                let body = vec![part!(set, &x), self.link(rel, false, x.clone(), y.clone())?];
                ready(&mut self.out, &walk, more(&x, &y), &v, body);
                let on = self.link(rel, false, y.clone(), z.clone())?;
                ready(&mut self.out, &walk, more(&x, &z), &v, vec![is(&walk, more(&x, &y)), on]);
                ready(&mut self.out, &me, with(&x, &own), &v, vec![is(&walk, more(&x, &x))]);
            }
            Set::Where { set, var, cond } => {
                let rows = format!("{me} rows");
                let body = vec![part!(set, &x)];
                ready(&mut self.out, &rows, with(&x, &own), &v, body);
                let vars: Vec<String> = [var.clone()].into_iter().chain(free.iter().cloned()).collect();
                let here = Around { rule: &rows, vars: &vars };
                let mut v = Vars::new(here);
                let mut body = sure(here.lit(&v));
                body.extend(self.cond(cond, here, &mut v)?);
                self.out.push(Rule { head: me.clone(), args: v.all(&vars), body });
            }
        }
        Ok(me)
    }
    /// What to add to a rule in which everything `around` is known.
    fn cond(&mut self, c: &Cond, around: Around, v: &mut Vars) -> Result<Vec<Lit>> {
        let read = |m: &Self, var: &str, s: &Source, v: &mut Vars| -> Result<(Lit, Term)> {
            let n = (m.columns)(&s.rel)?;
            if s.key.max(s.col) >= n || s.with.iter().any(|w| w.0 >= n) { return Err(Error::invalid(format!("`{}` has only {n} columns", s.rel))); }
            let t = v.fresh();
            let args = (0..n).map(|i| if i == s.key { v.of(var) } else if i == s.col { t.clone() } else { s.with.iter().find(|w| w.0 == i).map_or(Term::Any, |w| Term::Const(w.1.clone())) }).collect();
            Ok((Lit::Is(Atom { of: s.rel.clone(), base: true, args }), t))
        };
        Ok(match c {
            Cond::In(x, s) => { let p = self.set(s, around)?; vec![is(&p, [v.of(x)].into_iter().chain(v.all(&s.free())).collect())] }
            Cond::Link { var, rel, back, to } => {
                let p = self.set(to, around)?;
                let y = v.fresh();
                vec![self.link(rel, *back, v.of(var), y.clone())?, is(&p, [y].into_iter().chain(v.all(&to.free())).collect())]
            }
            Cond::Some(s) => self.count(s, 1, around, v)?,
            Cond::Count(s, op, n) => {
                let least = |m: &mut Self, n: i64, v: &mut Vars| m.count(s, n, around, v);
                match op {
                    Op::Ge => least(self, *n, v)?, Op::Gt => least(self, n + 1, v)?,
                    Op::Lt | Op::Le => self.not(&Cond::Count(s.clone(), Op::Ge, n + (*op == Op::Le) as i64), around, v)?,
                    Op::Eq => { let mut l = least(self, *n, v)?; l.extend(self.not(&Cond::Count(s.clone(), Op::Gt, *n), around, v)?); l }
                    Op::Ne => self.not(&Cond::Count(s.clone(), Op::Eq, *n), around, v)?,
                }
            }
            Cond::Test { var, from, test } => {
                if let [s] = from.as_slice() { let (l, t) = read(self, var, s, v)?; vec![l, Lit::Test(t, test.clone())] } else { self.any(&from.iter().map(|s| Cond::Test { var: var.clone(), from: vec![s.clone()], test: test.clone() }).collect::<Vec<_>>(), around, v)? }
            }
            Cond::Compare((a, x), op, (b, y), n) => {
                if let ([x], [y]) = (x.as_slice(), y.as_slice()) { let (l, s) = read(self, a, x, v)?; let (r, t) = read(self, b, y, v)?; vec![l, r, Lit::Compare(s, *op, t, *n)] } else {
                    self.any(&x.iter().flat_map(|x| y.iter().map(|y| Cond::Compare((a.clone(), vec![x.clone()]), *op, (b.clone(), vec![y.clone()]), *n)).collect::<Vec<_>>()).collect::<Vec<_>>(), around, v)?
                }
            }
            Cond::Not(c) => self.not(c, around, v)?,
            Cond::And(l) => { let mut out = vec![]; for c in l { out.extend(self.cond(c, around, v)?); } out }
            Cond::Or(l) => self.any(l, around, v)?,
        })
    }
    fn any(&mut self, l: &[Cond], around: Around, v: &mut Vars) -> Result<Vec<Lit>> { Ok(vec![Lit::Any { not: false, of: l.iter().map(|c| self.cond(c, around, v)).collect::<Result<_>>()? }]) }
    fn not(&mut self, c: &Cond, around: Around, v: &mut Vars) -> Result<Vec<Lit>> { Ok(vec![Lit::Any { not: true, of: vec![self.cond(c, around, v)?] }]) }
    fn count(&mut self, s: &Set, least: i64, around: Around, v: &mut Vars) -> Result<Vec<Lit>> {
        if least <= 0 { return Ok(vec![]); }
        let (p, free) = (self.set(s, around)?, s.free());
        let of = self.name("n");
        let mut w = Vars::new(around);
        let x = w.fresh();
        let names = w.all(&free);
        self.out.push(Rule { head: of.clone(), args: names.iter().cloned().chain([x.clone()]).collect(), body: vec![is(&p, [x].into_iter().chain(names).collect())] });
        // Being there once is the same as being there, and grows with it.
        if least == 1 { let y = v.fresh(); return Ok(vec![is(&of, v.all(&free).into_iter().chain([y]).collect())]); }
        Ok(vec![Lit::AtLeast { of, group: v.all(&free), least: least as usize }])
    }
}
