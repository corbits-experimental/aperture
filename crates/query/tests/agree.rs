//! The fast operations and the plain rules must give the same answer, down
//! to what is certain, for any plan over any facts.

use aperture_model::Result;
use aperture_query::relation::Take;
use aperture_query::rules::Mode;
use aperture_query::plan::Op;
use aperture_query::*;

/// Facts in a list. It may refuse to be asked in some ways, as real ones do.
struct Facts { name: &'static str, columns: &'static [&'static str], rows: Vec<(Vec<Val>, bool)>, needs: Option<usize>, open: Option<usize> }
impl Relation for Facts {
    fn name(&self) -> &str { self.name }
    fn columns(&self) -> &[&'static str] { self.columns }
    fn open(&self) -> Option<usize> { self.open }
    fn cost(&self, known: &[bool]) -> Option<f64> {
        if self.needs.is_some_and(|n| !known[n]) { return None; }
        Some(self.rows.len() as f64 / (1 + known.iter().filter(|k| **k).count()) as f64)
    }
    fn rows(&self, known: &[Option<Val>], _: &[bool], take: Take) -> Result<()> {
        for (r, s) in &self.rows { if r.iter().zip(known).all(|(v, k)| k.as_ref().is_none_or(|k| k == v)) { take(r, *s); } }
        Ok(())
    }
}
struct Dice(u64);
impl Dice { fn roll(&mut self, n: u64) -> u64 { self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (self.0 >> 33) % n } }

fn facts(d: &mut Dice) -> Database<'static> {
    let n = 2 + d.roll(14);
    let mut db = Database::default();
    let id = |x: u64| Val::Id(x as u32);
    let things = (0..n).map(|i| (vec![id(i), Val::Int(d.roll(4) as i64), Val::text(["a/x", "a/y", "ab/z"][d.roll(3) as usize])], d.roll(5) > 0)).collect();
    db.add(Facts { name: "thing", columns: &["thing", "size", "path"], rows: things, needs: None, open: None });
    for name in ["calls", "uses"] {
        // The same link may be there twice, once as a guess.
        let rows = (0..d.roll(n * 2 + 1)).map(|_| (vec![id(d.roll(n)), id(d.roll(n))], d.roll(3) > 0)).collect();
        // As a list, or as real ones are kept, some of them by way of hubs.
        if d.roll(2) == 0 { db.add(Facts { name, columns: &["from", "to"], rows, needs: None, open: None }); continue; }
        let hubs = d.roll(3) as u32;
        let mut pairs = |a: u64, b: u64| (0..if hubs == 0 { 0 } else { d.roll(5) }).map(|_| (d.roll(a) as u32, d.roll(b) as u32)).collect::<Vec<_>>();
        let (into, out) = (pairs(n, hubs as u64), pairs(hubs as u64, n));
        let links: Vec<(u32, u32, bool)> = rows.iter().map(|(r, s): &(Vec<Val>, bool)| (r[0].id().unwrap(), r[1].id().unwrap(), *s)).collect();
        let apart = d.roll(3) == 0;
        db.add(vocabulary::Linked::new(name, ["from", "to"], move || Ok(net::Draft { links: links.clone(), hubs, into: into.clone(), out: out.clone(), apart, ..Default::default() })));
    }
    let rows = (0..d.roll(n * 2)).map(|_| (vec![Val::text(["p", "q"][d.roll(2) as usize]), id(d.roll(n))], d.roll(4) > 0)).collect();
    db.add(Facts { name: "like", columns: &["pattern", "thing"], rows, needs: Some(0), open: None });
    let rows = (0..d.roll(n * 2)).map(|_| (vec![Val::text(["p", "q"][d.roll(2) as usize]), id(d.roll(n)), match d.roll(6) { 4 => Val::Unknown, 5 => Val::Unknown, x => Val::Int(x as i64) }], d.roll(4) > 0)).collect();
    db.add(Facts { name: "size", columns: &["of", "thing", "size"], rows, needs: None, open: Some(2) });
    db
}
/// What the generator may speak of: definitions, and things named around.
struct Scope<'a> { names: &'a [&'a str], vars: Vec<String>, next: &'a std::cell::Cell<u32> }
impl Scope<'_> { fn fresh(&self) -> String { self.next.set(self.next.get() + 1); format!("v{}", self.next.get()) } fn with(&self, v: &str) -> Scope<'_> { Scope { names: self.names, next: self.next, vars: self.vars.iter().cloned().chain([v.to_string()]).collect() } } }
fn rel(d: &mut Dice) -> &'static str { ["calls", "uses"][d.roll(2) as usize] }
fn set(d: &mut Dice, depth: u32, at: &Scope) -> Set {
    if !at.vars.is_empty() && d.roll(4) == 0 { return Set::Var(at.vars[d.roll(at.vars.len() as u64) as usize].clone()); }
    if depth == 0 || d.roll(6) == 0 {
        return match d.roll(if at.names.is_empty() { 5 } else { 8 }) {
            0 => Set::from("thing", vec![], 0),
            1 => Set::from("thing", vec![(1, Test::at_least(d.roll(4) as i64))], 0),
            2 => Set::from("thing", vec![(2, Test::Under("a".into())), (1, Test::not(Val::Int(1)))], 0),
            3 => Set::from("like", vec![(0, Test::Is(Val::text(["p", "q"][d.roll(2) as usize])))], 1),
            4 => Set::from("thing", vec![(0, Test::Is(Val::Id(d.roll(5) as u32)))], 0),
            _ => Set::name(at.names[d.roll(at.names.len() as u64) as usize]),
        };
    }
    let s = |d: &mut Dice| set(d, depth - 1, at);
    match d.roll(11) {
        0 => { let a = s(d); a.and(s(d)) }
        1 => { let a = s(d); a.or(s(d)) }
        2 => { let a = s(d); a.except(s(d)) }
        3 => { let a = s(d); a.link(rel(d), d.roll(2) == 0) }
        4 | 5 => { let of = s(d).into(); let avoid = if d.roll(3) == 0 { Some(s(d).into()) } else { None }; Set::Reach { of, rel: rel(d).into(), back: d.roll(2) == 0, start: d.roll(2) == 0, avoid } }
        6 => { let a = s(d); let w = if d.roll(3) == 0 { None } else { Some(s(d)) }; a.with(1 + d.roll(3) as usize, rel(d), d.roll(2) == 0, w) }
        7 => { let a = s(d); a.on_cycle(rel(d)) }
        _ => { let a = s(d); let v = at.fresh(); let c = cond(d, depth - 1, &at.with(&v)); a.filter(&v, c) }
    }
}
fn source(d: &mut Dice) -> Vec<plan::Source> { match d.roll(4) { 0 => vec![plan::Source::new("thing", 1), plan::Source { rel: "size".into(), key: 1, col: 2, with: vec![(0, Val::text("p"))] }], 1 => vec![plan::Source { rel: "size".into(), key: 1, col: 2, with: vec![] }], _ => vec![plan::Source::new("thing", 1)] } }
fn op(d: &mut Dice) -> Op { [Op::Eq, Op::Ne, Op::Lt, Op::Le, Op::Gt, Op::Ge][d.roll(6) as usize] }
fn cond(d: &mut Dice, depth: u32, at: &Scope) -> Cond {
    // Mostly about the innermost thing.
    let var = |d: &mut Dice| { let n = at.vars.len() as u64; at.vars[if d.roll(3) > 0 { n - 1 } else { d.roll(n) } as usize].clone() };
    let leaf = |d: &mut Dice| match d.roll(3) {
        0 => Cond::Test { var: var(d), from: source(d), test: if d.roll(3) == 0 { Test::Is(Val::Int(d.roll(4) as i64)) } else { Test::Than(op(d), Val::Int(d.roll(4) as i64)) } },
        1 => { let a = (var(d), source(d)); let o = op(d); let b = (var(d), source(d)); Cond::Compare(a, o, b, if d.roll(2) == 0 { 0 } else { d.roll(5) as i64 - 2 }) }
        _ => Cond::Test { var: var(d), from: vec![plan::Source::new("thing", 2)], test: Test::Like { glob: "a*".into(), path: false } },
    };
    if depth == 0 { return leaf(d); }
    let c = |d: &mut Dice| cond(d, depth - 1, at);
    match d.roll(10) {
        0 => { let a = c(d); Cond::And(vec![a, c(d)]) }
        1 => { let a = c(d); Cond::Or(vec![a, c(d)]) }
        2 => Cond::Not(c(d).into()),
        3 | 4 => { let v = var(d); Cond::In(v, set(d, depth - 1, at).into()) }
        5 | 6 => { let v = var(d); Cond::Link { var: v, rel: rel(d).into(), back: d.roll(2) == 0, to: set(d, depth - 1, at).into() } }
        7 => Cond::Some(set(d, depth - 1, at).into()),
        8 => { let s = set(d, depth - 1, at).into(); Cond::Count(s, op(d), d.roll(4) as i64) }
        _ => leaf(d),
    }
}

/// How many seeds; the four tests that share the work run at once.
const SEEDS: u64 = 4_000;
fn compare(part: u64) {
    let (mut run, mut full, mut unsure, mut recursive, mut wide) = (0, 0, 0, 0, 0);
    for seed in (0..SEEDS).map(|s| s * 4 + part) {
        let mut d = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let db = facts(&mut d);
        let next = std::cell::Cell::new(0);
        let at = |names: &'static [&'static str]| Scope { names, vars: vec![], next: &next };
        let define = vec![("one".into(), set(&mut d, 3, &at(&["one"]))), ("two".into(), set(&mut d, 2, &at(&["one", "two"])))];
        let mut around = at(&["one", "two"]);
        let mut find = vec![];
        for _ in 0..1 + d.roll(5) / 3 + d.roll(9) / 8 { let s = set(&mut d, 2, &around); let v = around.fresh(); around = Scope { names: &["one", "two"], next: &next, vars: around.vars.iter().cloned().chain([v.clone()]).collect() }; find.push((v, s)); }
        let keep = (d.roll(4) > 0).then(|| cond(&mut d, 2, &around));
        let plan = Plan { define, find, keep };
        // Some have no single meaning; both sides must say so.
        if plan.check().is_err() { assert!(fast::run(&plan, &db).is_err()); continue; }
        run += 1;
        wide += (plan.find.len() > 1) as u32;
        recursive += format!("{:?}", plan.define[0].1).contains("Name(\"one\")") as u32;
        let rules = plan.rules(&|n| Ok(db.get(n)?.columns().len())).unwrap();
        let slow = rules.run(&db, Mode::New).unwrap_or_else(|e| panic!("seed {seed}: {e}\n{plan:?}\n{rules}"));
        // The very literal way takes long; it is a check of the other one.
        if seed % 5 == part { assert_eq!(slow, rules.run(&db, Mode::Naive).unwrap(), "seed {seed}: the two ways to run rules differ\n{plan:?}\n{rules}"); }
        let mut quick = fast::run(&plan, &db).unwrap().rows;
        quick.sort_unstable();
        assert_eq!(slow, quick, "seed {seed}\n{plan:?}\n{rules}");
        full += !slow.is_empty() as u32;
        unsure += slow.iter().any(|r| !r.1) as u32;
    }
    println!("{run} plans compared, {full} with an answer, {unsure} partly uncertain, {recursive} defined through themselves, {wide} with rows of several things");
    assert!(run > 1500 && full > 700 && unsure > 400 && recursive > 200 && wide > 500);
}
#[test] fn fast_answers_are_what_the_rules_say_0() { compare(0) }
#[test] fn fast_answers_are_what_the_rules_say_1() { compare(1) }
#[test] fn fast_answers_are_what_the_rules_say_2() { compare(2) }
#[test] fn fast_answers_are_what_the_rules_say_3() { compare(3) }

fn links(rows: &[(u32, u32, bool)]) -> Database<'static> {
    let mut db = Database::default();
    db.add(Facts { name: "calls", columns: &["from", "to"], rows: rows.iter().map(|(a, b, s)| (vec![Val::Id(*a), Val::Id(*b)], *s)).collect(), needs: None, open: None });
    let mut all: Vec<u32> = rows.iter().flat_map(|r| [r.0, r.1]).collect();
    all.sort_unstable();
    all.dedup();
    db.add(Facts { name: "thing", columns: &["thing"], rows: all.into_iter().map(|i| (vec![Val::Id(i)], true)).collect(), needs: None, open: None });
    db
}
fn ids(b: &sets::Bits) -> Vec<u32> { b.iter().collect() }
#[test]
fn a_guess_never_makes_an_absence_certain() {
    // 1 calls 2 for sure, 3 perhaps; nobody calls 1 or 4.
    let db = links(&[(1, 2, true), (1, 3, false), (4, 4, true)]);
    let all = || Set::from("thing", vec![], 0);
    let uncalled = fast::run(&Plan::find(all().except(all().step("calls"))), &db).unwrap().found();
    assert_eq!((ids(&uncalled.yes), ids(&uncalled.may)), (vec![1], vec![1, 3]));
}
#[test]
fn a_route_prefers_certain_links() {
    let db = links(&[(1, 9, false), (1, 2, true), (2, 3, true), (3, 9, true), (9, 8, false)]);
    let (from, none): (sets::Bits, sets::Bits) = ([1].into_iter().collect(), Default::default());
    let calls = aperture_query::plan::Way { rel: "calls".into(), rests: true, from: Set::from("thing", vec![], 0), avoid: None, end: None, guess: None };
    let way = |to: u32, avoid: &sets::Bits| fast::Routes::new(&db, &calls, &from, avoid).to(to);
    assert_eq!(way(9, &[2].into_iter().collect()).unwrap().unwrap(), [(1, true), (9, false)]);
    assert_eq!(way(9, &none).unwrap().unwrap(), [(1, true), (2, true), (3, true), (9, true)]);
    assert_eq!(way(8, &none).unwrap().unwrap(), [(1, true), (9, false), (8, false)]);
    assert!(way(77, &none).unwrap().is_none());
    // Of ways as long as each other, the one with fewer guesses.
    let db = links(&[(1, 2, false), (1, 3, false), (2, 9, false), (3, 9, true), (9, 8, true), (2, 8, false)]);
    let way = |to: u32| fast::Routes::new(&db, &calls, &from, &none).to(to);
    assert_eq!(way(9).unwrap().unwrap(), [(1, true), (3, false), (9, true)]);
    assert_eq!(way(8).unwrap().unwrap(), [(1, true), (2, false), (8, false)]);
}
#[test]
fn mistakes_are_named() {
    let db = links(&[(1, 2, true)]);
    let say = |p: Plan| fast::run(&p, &db).err().unwrap().to_string();
    assert!(say(Plan::find(Set::name("x"))).contains("`x` is not defined"));
    assert!(say(Plan::find(Set::from("kalls", vec![], 0))).contains("available: calls, thing"));
    let odd = Plan::find(Set::name("odd")).defining("odd", Set::from("thing", vec![], 0).except(Set::name("odd")));
    assert!(say(odd).contains("`odd` is defined by what is not in it"));
}
/// What nothing of another colour calls: for each thing it is another set that
/// must not call it, which must not be made from all there is.
#[test]
fn another_set_for_each_thing_is_not_made_from_all() {
    struct Colour(std::sync::Arc<std::sync::atomic::AtomicUsize>, u32);
    impl Relation for Colour {
        fn name(&self) -> &str { "colour" }
        fn columns(&self) -> &[&'static str] { &["thing", "colour"] }
        fn cost(&self, known: &[bool]) -> Option<f64> { Some(if known[0] { 1.0 } else { self.1 as f64 }) }
        fn rows(&self, known: &[Option<Val>], _: &[bool], take: Take) -> Result<()> {
            let of = known[0].as_ref().and_then(|v| v.id());
            for i in of.map_or(0..self.1, |i| i..i + 1) {
                self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let r = [Val::Id(i), Val::Int((i % 7) as i64)];
                if r.iter().zip(known).all(|(v, k)| k.as_ref().is_none_or(|k| k == v)) { take(&r, true); }
            }
            Ok(())
        }
    }
    let (n, read) = (2000, std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)));
    let calls = |i: u32| (i + if i % 2 == 0 { 7 } else { 1 }) % n;
    let mut db = links(&(0..n).map(|i| (i, calls(i), true)).collect::<Vec<_>>());
    db.add(Colour(read.clone(), n));
    let (all, colour) = (|| Set::from("thing", vec![], 0), |v: &str| (v.to_string(), vec![plan::Source::new("colour", 1)]));
    let other = Set::Where { set: all().into(), var: "a".into(), cond: Cond::Compare(colour("a"), Op::Ne, colour("f"), 0).into() };
    let none = Cond::Not(Cond::Link { var: "f".into(), rel: "calls".into(), back: true, to: other.into() }.into());
    let p = Plan::find(Set::Where { set: all().into(), var: "f".into(), cond: none.into() });
    let found = fast::run(&p, &db).unwrap().found();
    let called: std::collections::BTreeSet<u32> = (0..n).filter(|i| i % 7 != calls(*i) % 7).map(calls).collect();
    assert_eq!(ids(&found.yes), (0..n).filter(|i| !called.contains(i)).collect::<Vec<_>>());
    let read = read.load(std::sync::atomic::Ordering::Relaxed);
    assert!(read < 10 * n as usize, "{read} facts read for {n} things");
}
