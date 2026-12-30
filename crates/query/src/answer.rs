//! From a checked query and the facts to a table.

use crate::check::{Checked, Col, Having};
use crate::fast::{self, Step};
use crate::plan::{Plan, Set, Test};
use crate::relation::{Link, Val};
use crate::sets::Bits;
use crate::words::Sort;
use aperture_model::{Error, Result};
use serde_json::{Value, json};
use std::cmp::Ordering;
use std::collections::HashMap;

pub use crate::world::{Thing,World,named};
pub struct Table { pub(crate) structured:Vec<bool>, pub columns: Vec<String>, pub rows: Vec<Vec<Value>>, /// How sure each row is.
    pub sure: Vec<Sure>, /// Rows left out by the limit.
    pub more: usize, /// Rows left out as they rest only on a name.
    pub guesses: usize, pub steps: Vec<Step>, pub notes: Vec<String>, /// If asked for: what each row found.
    pub found: Vec<Place>, /// The revision whose things were left out.
    pub since: Option<String> }
/// The things of a row, by their names in the query, and the way that leads
/// to them if it is a path.
#[derive(Clone, Debug, Default)]
pub struct Place { pub things: Vec<(String, Thing)>, pub trail: Vec<(Thing, Sure)> }
type Rows = Vec<(Vec<u32>, bool)>;
/// The things of each row by their lasting names, and if the row is certain.
pub type Keys = HashMap<Vec<String>, bool>;

/// The rows as another version can compare them.
pub fn keys(q: &Checked, w: &dyn World) -> Result<Keys> {
    let mut out = Keys::new();
    for (r, sure) in fast::run(&q.plan, w.db())?.rows { *out.entry(r.iter().map(|i| w.thing(*i).key).collect()).or_default() |= sure; }
    Ok(out)
}
/// A pattern without a `/` is one of names. Where files could stand as well, it
/// is said if it would fit some.
fn read_as_names(q: &Checked, w: &dyn World) -> Result<Vec<String>> {
    let mut out = vec![];
    for n in q.named.iter().filter(|n| n.files && !n.path && n.within.is_none() && n.text.contains('*')) {
        let glob = format!("**/{}", n.text);
        let files = Set::from("things", vec![(1, Test::Is(Val::text("file"))), (4, Test::Like { glob: glob.clone(), path: true })], 0);
        let many = fast::run(&Plan::find(files), w.db())?.rows.len();
        if many > 0 { out.push(format!("\"{}\" stands for names of functions, types and other symbols. For the {many} file{} that it fits, write \"{glob}\".", n.text, if many == 1 { "" } else { "s" })); }
    }
    Ok(out)
}

/// A bare name can be that of several definitions. All of them are meant, which
/// is easily taken for an answer about one.
fn several(q: &Checked, w: &dyn World) -> Result<Vec<String>> {
    let mut out: Vec<String> = vec![];
    for n in q.named.iter().filter(|n| !n.path && n.of.is_none() && n.within.is_none() && !n.text.contains(['*', '#'])) {
        // Functions and types first: a field of the same name seldom matters.
        let kind = |k: &str| Set::from("things", vec![(1, Test::Is(Val::text(k)))], 0);
        let main = n.set.clone().and(kind("function").or(kind("type")));
        let mut all: Vec<String> = fast::run(&Plan::find(main), w.db())?.rows.iter().filter_map(|(r, _)| { let t = w.thing(*r.first()?); Some(format!("{}#{}", t.place.rsplit_once(':')?.0, t.label)) }).collect();
        all.sort_unstable();
        all.dedup();
        if all.len() < 2 { continue; }
        let says = format!("\"{}\" is the name of {} definitions, and all of them count here: {}{}. For only one of them write it as in this list.", n.text, all.len(), all.iter().take(4).map(|k| format!("\"{k}\"")).collect::<Vec<_>>().join(", "), if all.len() > 4 { ", …" } else { "" });
        if !out.contains(&says) { out.push(says); }
    }
    Ok(out)
}
fn remarks(q: &Checked, w: &dyn World) -> Result<Vec<String>> { let mut n = several(q, w)?; n.extend(read_as_names(q, w)?); n.extend(w.notes()); Ok(n) }

/// How a value that nobody knows is shown.
const UNKNOWN: &str = "unknown";
fn number(v: &Value) -> Option<Val> {
    let v = v.as_array().and_then(|a| a.first()).unwrap_or(v);
    v.as_i64().map(Val::Int).or_else(|| v.as_f64().map(Val::real))
}
fn compare(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::String(a), Value::String(b)) => a.cmp(b),
        (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
        _ => number(a).cmp(&number(b)),
    }
}
/// `12`, or `[12, 15]` if it is only known to lie between them.
fn range(low: usize, high: usize) -> Value { if low == high { json!(low) } else { json!([low, high]) } }
pub use aperture_model::date;

/// `then` holds what an old version had, for `new since` and `gone since`.
pub fn answer(q: &Checked, w: &dyn World, then: Option<&Keys>, near: Option<&Keys>, limit: usize, guesses: Option<usize>, places: bool) -> Result<Table> {
    let db = w.db();
    let got = fast::run(&q.plan, db)?;
    let mut rows: Rows = got.rows;
    if let Some(then) = then {
        // Certainly new is only what the old version cannot have had.
        rows.retain_mut(|(r, sure)| match then.get(&r.iter().map(|i| w.thing(*i).key).collect::<Vec<_>>()) { Some(true) => false, Some(false) => { *sure = false; true } None => true });
    }
    let limit = q.limit.map_or(limit, |l| l as usize);
    let shown = || q.show.iter().chain(&q.group).map(|c| &c.1).chain(q.sort.iter().map(|c| &c.0)).any(|c| places || matches!(c, Col::Route));
    let way = q.way.as_ref().filter(|y| y.guess.is_some() && then.is_none() && q.group.is_empty() && rows.iter().any(|r| !r.1) || shown());
    let (from, avoid) = match way { Some(y) => {
        let set = |s: &Set| -> Result<Bits> { Ok(fast::run(&Plan { define: q.plan.define.clone(), find: vec![("it".into(), s.clone())], keep: None }, db)?.found().may) };
        (set(&y.from)?, y.avoid.as_ref().map(set).transpose()?.unwrap_or_default())
    } _ => Default::default() };
    let mut paths = match way { Some(y) => Some(Paths { routes: fast::Routes::new(db, y, &from, &avoid), guess: y.guess.map(|g| db.link(g, false)).transpose()? }), None => None };
    let (mut out, sort): (Vec<(Vec<Value>, bool, Vec<Value>)>, Vec<bool>) = if q.group.is_empty() {
        let mut sure: Vec<Sure> = rows.iter().map(|r| Sure::of(r.1)).collect();
        // What an older version may have had is a guess however it is found.
        if then.is_none() && let Some(p) = paths.as_mut().filter(|p| p.guess.is_some()) {
            for (s, r) in sure.iter_mut().zip(&rows).filter(|x| *x.0 == Sure::Possibly) { if p.to(*r.0.last().unwrap())?.iter().all(|x| x.1 < Sure::Possibly) { *s = Sure::Likely; } }
        }
        // Only what the order needs is worked out for all rows.
        let order: Vec<Vec<Value>> = values(q, w, &q.sort.iter().map(|s| &s.0).collect::<Vec<_>>(), &rows, &mut paths)?;
        let mut at: Vec<usize> = (0..rows.len()).collect();
        let far = |i: usize| sure[i] == Sure::Possibly && near.is_none_or(|n| !n.contains_key(&rows[i].0.iter().map(|i| w.thing(*i).key).collect::<Vec<_>>()));
        if q.sort.is_empty() { at.sort_by_cached_key(|i| (sure[*i], far(*i), rows[*i].0.iter().map(|i| w.thing(*i).place).collect::<Vec<_>>())); } else { at.sort_by(|a, b| by(&order[*a], &order[*b], &q.sort.iter().map(|s| s.1).collect::<Vec<_>>()).then(sure[*a].cmp(&sure[*b]))); }
        // Many guesses after a few certain rows only hide those.
        let mut left = 0;
        if let Some(most) = guesses.filter(|_| q.limit.is_none()) {
            let mut n = 0;
            at.retain(|i| !far(*i) || { n += 1; n <= most });
            left = n.saturating_sub(most);
        }
        let more = at.len().saturating_sub(limit);
        at.truncate(limit);
        let (rows, sure): (Rows, Vec<Sure>) = at.into_iter().map(|i| (std::mem::take(&mut rows[i]), sure[i])).unzip();
        let v = values(q, w, &q.show.iter().map(|s| &s.1).collect::<Vec<_>>(), &rows, &mut paths)?;
        let found = if !places { vec![] } else { rows.iter().map(|(r, _)| Ok(Place {
            things: q.items.iter().zip(r).map(|((n, _), i)| (n.clone(), w.thing(*i))).collect(),
            trail: match paths.as_mut() { Some(p) => p.to(*r.last().unwrap())?.into_iter().map(|(i, s)| (w.thing(i), s)).filter(|t| !t.0.label.is_empty()).collect(), None => vec![] },
        })).collect::<Result<_>>()? };
        return Ok(Table { structured:q.show.iter().map(|(_,c)|matches!(c,Col::Prop{sort:Sort::Json,..})).collect(), columns: q.show.iter().map(|s| s.0.clone()).collect(), rows: v, sure, more, guesses: left, steps: got.steps, notes: remarks(q, w)?, found, since: None });
    } else { (groups(q, w, &rows, &mut paths)?, q.sort.iter().map(|s| s.1).collect()) };
    out.sort_by(|a, b| by(&a.2, &b.2, &sort));
    let more = out.len().saturating_sub(limit);
    out.truncate(limit);
    let sure = out.iter().map(|r| Sure::of(r.1)).collect();
    Ok(Table { structured:q.show.iter().map(|(_,c)|matches!(c,Col::Prop{sort:Sort::Json,..})).collect(), columns: q.show.iter().map(|s| s.0.clone()).collect(), rows: out.into_iter().map(|r| r.0).collect(), sure, more, guesses: 0, steps: got.steps, notes: remarks(q, w)?, found: vec![], since: None })
}
fn by(a: &[Value], b: &[Value], down: &[bool]) -> Ordering { a.iter().zip(b).zip(down).map(|((a, b), d)| match (a.as_str() == Some(UNKNOWN), b.as_str() == Some(UNKNOWN)) { (true, false) => Ordering::Greater, (false, true) => Ordering::Less, _ => if *d { compare(b, a) } else { compare(a, b) } }).find(|o| o.is_ne()).unwrap_or(Ordering::Equal) }

/// How sure an answer is, the surest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sure { Yes, /// Each step is known, but something on the way can prevent it.
    Likely, /// It rests on a guess.
    Possibly }
impl Sure {
    fn of(certain: bool) -> Sure { if certain { Sure::Yes } else { Sure::Possibly } }
    pub fn word(self) -> &'static str { match self { Sure::Yes => "yes", Sure::Likely => "likely", Sure::Possibly => "possibly" } }
    /// Behind a step of a path.
    fn mark(self) -> &'static str { match self { Sure::Yes => "", Sure::Likely => "?", Sure::Possibly => "??" } }
}
/// The paths of a `find … path`.
struct Paths<'a, 'd> { routes: fast::Routes<'a, 'd>, guess: Option<Link<'a, 'd>> }
impl Paths<'_, '_> {
    /// Each step, and how sure the link to it is.
    fn to(&mut self, thing: u32) -> Result<Vec<(u32, Sure)>> {
        let steps = self.routes.to(thing)?.unwrap_or_default();
        let mut out: Vec<(u32, Sure)> = vec![];
        for (i, certain) in steps {
            let mut sure = if certain { Sure::Yes } else { Sure::Likely };
            if !certain && let (Some(g), Some((from, _))) = (&self.guess, out.last()) { g.of(*from, &mut |j, _| if j == i { sure = Sure::Possibly; })?; }
            out.push((i, sure));
        }
        Ok(out)
    }
}

use crate::fast::near;
/// Columns that belong to single rows.
fn values(q: &Checked, w: &dyn World, cols: &[&Col], rows: &Rows, paths: &mut Option<Paths>) -> Result<Vec<Vec<Value>>> {
    let db = w.db();
    let things: Vec<&[u32]> = rows.iter().map(|r| r.0.as_slice()).collect();
    let counted: Vec<Option<Vec<(usize, usize)>>> = cols.iter().map(|c| if let Col::Count(s) = c { fast::count(db, &q.plan, s, &things) } else { Ok(None) }).collect::<Result<_>>()?;
    let sets: Vec<Set> = cols.iter().zip(&counted).filter_map(|(c, n)| if let Col::Count(s) | Col::List(s) = c && n.is_none() { Some(s.clone()) } else { None }).collect();
    let found = if sets.is_empty() { vec![] } else { fast::each(db, &q.plan, &sets, &things)? };
    let named = |i: u32| { let t = w.thing(i); json!(if t.place.is_empty() || t.place == t.label { t.label } else { format!("{} {}", t.label, t.place) }) };
    rows.iter().enumerate().map(|(n, (r, _))| {
        let mut k = 0;
        cols.iter().zip(&counted).map(|(c, all)| Ok(match c {
            Col::Thing(i) => named(r[*i]),
            Col::Near { of, via } => near(db, r[*of], via)?.map_or(Value::Null, named),
            Col::Prop { of, via, from, sort } => {
                let v = match near(db, r[*of], via)? { Some(i) => fast::values(db, from, i)?, None => vec![] };
                let show = |v: &Val| match (v, sort) { (Val::Int(i), Sort::YesNo) => json!(*i != 0), (Val::Int(i), Sort::Date) => json!(date(*i)), (Val::Int(i), _) => json!(i), (Val::Real(r), _) => json!(r.get()), (Val::Text(t), Sort::Json) => serde_json::from_str(t).unwrap_or(Value::Null), (Val::Text(t), _) => json!(t.to_string()), (Val::Id(i), _) => json!(w.thing(*i).label), (Val::Unknown, _) => json!(UNKNOWN) };
                match v.as_slice() { [] => Value::Null, [x] => show(&x.0), v => { let mut v: Vec<Value> = v.iter().map(|x| show(&x.0)).collect(); v.sort_by(compare); json!(v.iter().map(|v| v.as_str().map_or(v.to_string(), str::to_string)).collect::<Vec<_>>().join(", ")) } }
            }
            Col::Count(_) => match all { Some(all) => range(all[n].0, all[n].1), None => { k += 1; let f = &found[n][k - 1]; range(f.yes.len(), f.may.len()) } },
            Col::List(_) => { k += 1; let f = &found[n][k - 1]; let mut v: Vec<String> = f.iter().map(|(i, s)| format!("{}{}", w.thing(i).label, if s { "" } else { "?" })).collect(); v.sort(); let more = v.len().saturating_sub(20); v.truncate(20); if more > 0 { v.push(format!("and {more} more")); } json!(v) }
            Col::Route => {
                let i = *r.last().unwrap();
                let steps = paths.as_mut().unwrap().to(i)?;
                let mut file = String::new();
                let mut v: Vec<String> = steps.iter().map(|(i, s)| {
                    let mut t = w.thing(*i).label;
                    // `(src/a.ts:3)`, and `(:4)` while it stays in that file.
                    if let Some((at, line)) = t.rfind(" (").and_then(|k| Some((k + 2, k + 2 + t[k + 2..].strip_suffix(')')?.rfind(':')?))) {
                        if t[at..line] == file { t.replace_range(at..line, ""); } else { file = t[at..line].into(); }
                    }
                    format!("{t}{}", s.mark())
                }).collect();
                // Steps that are no place in the code have no name.
                v.retain(|s| !s.trim_end_matches('?').is_empty());
                v.dedup();
                json!(v.join(" → "))
            }
            _ => return Err(Error::invalid("only a group has this")),
        })).collect()
    }).collect()
}

/// Shown values, certainty, and values to sort by, of each group.
fn groups(q: &Checked, w: &dyn World, rows: &Rows, paths: &mut Option<Paths>) -> Result<Vec<(Vec<Value>, bool, Vec<Value>)>> {
    let keys = values(q, w, &q.group.iter().map(|g| &g.1).collect::<Vec<_>>(), rows, paths)?;
    let mut by: Vec<(Vec<Value>, Vec<usize>)> = vec![];
    let mut at: HashMap<String, usize> = HashMap::new();
    for (i, k) in keys.into_iter().enumerate() {
        let mut key = k.clone();
        for v in &mut key {
            if v.is_f64() && let Some(Val::Real(r)) = number(v) && let Some(n) = r.integer() { *v = json!(n); }
        }
        let n = *at.entry(Value::from(key).to_string()).or_insert_with(|| { by.push((k, vec![])); by.len() - 1 });
        by[n].1.push(i);
    }
    // Numbers that are added up, once for all rows.
    fn inner<'a>(h: &'a Having, out: &mut Vec<&'a Col>) { match h { Having::Is(c, ..) => out.push(c), Having::Not(h) => inner(h, out), Having::And(v) | Having::Or(v) => for h in v { inner(h, out); } } }
    let mut all: Vec<&Col> = q.show.iter().map(|s| &s.1).chain(q.sort.iter().map(|s| &s.0)).collect();
    if let Some(h) = &q.having { inner(h, &mut all); }
    let need: Vec<&Col> = all.into_iter().filter_map(|c| if let Col::Sum(x) | Col::Max(x) = c { Some(&**x) } else { None }).collect();
    let nums = values(q, w, &need, rows, paths)?;
    let place = |c: &Col| need.iter().position(|n| std::ptr::eq(*n, c)).unwrap();
    let value = |c: &Col, k: &[Value], v: &[usize]| -> Value {
        match c {
            Col::Rows => range(v.iter().filter(|i| rows[**i].1).count(), v.len()),
            Col::Different(p) => { let set = |sure: bool| v.iter().filter(|i| !sure || rows[**i].1).map(|i| rows[*i].0[*p]).collect::<std::collections::HashSet<_>>().len(); range(set(true), set(false)) }
            Col::Sum(_) | Col::Max(_) if v.iter().any(|i| !rows[*i].1) => json!(UNKNOWN),
            Col::Sum(c) => {
                let p = place(c);
                let mut integers = 0i128;
                let mut reals = None;
                for i in v {
                    let n = &nums[*i][p];
                    if let Some(i) = n.as_i64() { integers += i128::from(i); }
                    else if let Some(r) = n.as_f64() { *reals.get_or_insert(0.0) += r; }
                    else { return json!(UNKNOWN); }
                }
                if let Some(r) = reals {
                    let total = r + integers as f64;
                    if total.is_finite() { json!(total) } else { json!(UNKNOWN) }
                } else {
                    i64::try_from(integers).map_or_else(|_| json!(UNKNOWN), Value::from)
                }
            }
            Col::Max(c) => { let p = place(c); if v.iter().any(|i| nums[*i][p] == UNKNOWN || nums[*i][p].is_array() || nums[*i][p].is_null()) { json!(UNKNOWN) } else { v.iter().map(|i| &nums[*i][p]).max_by(|a, b| compare(a, b)).cloned().unwrap_or(Value::Null) } }
            c => q.group.iter().position(|g| format!("{:?}", g.1) == format!("{c:?}")).map_or(Value::Null, |i| k[i].clone()),
        }
    };
    fn holds(h: &Having, value: &dyn Fn(&Col) -> Value) -> (bool, bool) {
        match h {
            Having::Is(c, op, n) => {
                let v = value(c);
                if let (Value::Array(x), Val::Int(n)) = (&v, n) {
                    return fast::between(*op, x[0].as_i64().unwrap_or(0), x[1].as_i64().unwrap_or(0), *n);
                }
                let Some(v) = number(&v) else { return (false, true) };
                let yes = op.ok(&v, n);
                (yes, yes)
            }
            Having::Not(h) => { let (a, b) = holds(h, value); (!b, !a) }
            Having::And(v) => v.iter().map(|h| holds(h, value)).fold((true, true), |a, b| (a.0 && b.0, a.1 && b.1)),
            Having::Or(v) => v.iter().map(|h| holds(h, value)).fold((false, false), |a, b| (a.0 || b.0, a.1 || b.1)),
        }
    }
    let mut out = vec![];
    for (k, v) in &by {
        let mut sure = v.iter().any(|i| rows[*i].1);
        if let Some(h) = &q.having { let (yes, may) = holds(h, &|c| value(c, k, v)); if !may { continue; } sure &= yes; }
        out.push((q.show.iter().map(|c| value(&c.1, k, v)).collect(), sure, q.sort.iter().map(|c| value(&c.0, k, v)).collect()));
    }
    if q.sort.is_empty() { out.sort_by_cached_key(|r: &(Vec<Value>, bool, Vec<Value>)| serde_json::to_string(&r.0).unwrap_or_default()); }
    Ok(out)
}

#[cfg(test)]
mod numeric_tests {
    use crate::relation::Database;
    use super::*;
    use crate::plan::Source;
    use crate::words::{Kind, Prop, Words};

    #[test]
    fn exact_mixed_order_and_hash() {
        let big = 9_007_199_254_740_993i64;
        assert!(compare(&json!(big), &json!(big as f64)).is_gt());
        assert!(Val::Int(i64::MAX) < Val::real(i64::MAX as f64));
        assert!(Val::real(-0.5) < Val::Int(0));
        for i in [i64::MIN, -1, 0, 42] {
            let keys = std::collections::HashSet::from([Val::Int(i)]);
            assert!(keys.contains(&Val::real(i as f64)));
        }
        assert_eq!(Val::real(-0.0), Val::real(0.0));
        for n in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(Val::real(n), Val::Unknown);
        }
    }

    #[test]
    fn decimal_properties() {
        struct Data(Database<'static>);
        impl World for Data {
            fn db(&self) -> &Database<'_> { &self.0 }
            fn thing(&self, id: u32) -> Thing { Thing { label: id.to_string(), ..Thing::default() } }
        }
        let mut data = Data(Database::default());
        data.0.add(crate::vocabulary::Told::new("items", &["id", "score"], 4, |i, _, emit| {
            let score = match i { 0 => Val::Int(2), 1 => Val::real(-0.25), 2 => Val::real(2.0), _ => Val::real(1.5) };
            emit(&[Val::Id(i), score]);
            Some(())
        }));
        let mut w = Words::default();
        w.kinds.push(Kind { word: "items", gives: "item", set: Set::from("items", vec![], 0) });
        w.props.push(Prop { word: "score", of: &["item"], sort: Sort::Number, from: Source::new("items", 1), old: None });
        let query = |src: &str| {
            let q = crate::syntax::parse(src, &w).unwrap();
            assert_eq!(q, crate::syntax::parse(&q.to_string(), &w).unwrap());
            let checked = crate::check::check(&q, src, &w, 0).unwrap();
            answer(&checked, &data, None, None, 100, None, false).unwrap().rows
        };
        let rows = query("find items a where a.score >= -0.25 and a.score < 2 sort by a.score asc show a.score");
        assert_eq!(json!(rows), json!([[-0.25], [1.5]]));
        assert_eq!(query("find items a where a.score = 2.0").len(), 2);
        assert_eq!(query("find items a where a.score > -9223372036854775808").len(), 4);
        assert_eq!(query("find items a where a.score = 1.5e0").len(), 1);
        assert_eq!(query("find items a, b where a.score = b.score").len(), 6);
        let rows = query("find items a group by a.score having sum(a.score) > 3.5 show count");
        assert_eq!(json!(rows), json!([[2]]));
        assert!(crate::syntax::parse("find items a where a.score = 1e999", &w).is_err());
    }
}
