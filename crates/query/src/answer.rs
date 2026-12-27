//! From a checked query and the facts to a table.

use crate::check::{Checked, Col, Having};
use crate::fast::{self, Step};
use crate::plan::{Plan, Set, Test};
use crate::relation::{Database, Link, Val};
use crate::sets::Bits;
use crate::syntax::{Problem, wrong};
use crate::words::Sort;
use aperture_model::nearest;
use aperture_model::{Error, Result};
use serde_json::{Value, json};
use std::cmp::Ordering;
use std::collections::HashMap;

/// How a thing is shown. `key` is the same in every version of a project.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Thing { pub label: String, pub place: String, pub key: String }
/// One version of a project.
pub trait World { fn db(&self) -> &Database<'_>; fn thing(&self, id: u32) -> Thing;
    /// What to say along with the answer.
    fn notes(&self) -> Vec<String> { vec![] }
    /// What a property can be in any project. That this one has none of it is
    /// an answer and no mistake, so that a rule can go from one to another.
    fn known(&self, _property: &str) -> Vec<&'static str> { vec![] } }

pub struct Table { pub columns: Vec<String>, pub rows: Vec<Vec<Value>>, /// How sure each row is.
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
/// Do all things named in quotes exist?
pub fn named(q: &Checked, w: &dyn World) -> Result<Vec<Problem>> {
    let mut out = vec![];
    for n in &q.named {
        // What cannot be listed cannot be missed.
        if n.of.is_some() && n.near.iter().any(|(r, ..)| w.db().get(r).is_ok_and(|r| r.cost(&vec![false; r.columns().len()]).is_none())) { continue; }
        if !fast::run(&Plan::find(n.set.clone()), w.db())?.rows.is_empty() { continue; }
        let (name, path) = (&n.text, n.path);
        let mut all: Vec<String> = vec![];
        for (rel, with, col) in &n.near { w.db().lookup(rel, &vec![None; w.db().get(rel)?.columns().len()], &[], &mut |r, _| if with.iter().all(|(c, t)| t.ok(&r[*c])) && let Val::Text(t) = &r[*col] { all.push(t.to_string()); })?; }
        all.sort_unstable();
        all.dedup();
        if let Some(of) = &n.of {
            if w.known(of).contains(&name.as_str()) { continue; }
            all.retain(|v| !v.is_empty());
            // Part of a name is what people know: `"Ada"` of `"Ada L."`.
            let small = name.to_lowercase();
            let like: Vec<&String> = all.iter().filter(|v| v.to_lowercase().contains(&small)).collect();
            if let [one] = like[..] { out.push(wrong(n.at, format!("no `{of}` is \"{name}\"")).or(format!("\"{one}\""))); continue; }
            if !like.is_empty() && all.len() > 12 {
                let more = like.len().saturating_sub(5);
                out.push(wrong(n.at, format!("no `{of}` is \"{name}\"; it is part of {}{}", like.iter().take(5).map(|v| format!("\"{v}\"")).collect::<Vec<_>>().join(", "), if more > 0 { format!(" and {more} more") } else { String::new() })));
                continue;
            }
            let p = wrong(n.at, format!("no `{of}` is \"{name}\"{}", if all.len() <= 12 { format!("; there is {}", all.join(", ")) } else { String::new() }));
            out.push(match nearest(name, all.iter().map(String::as_str)) { Some(n) => p.or(format!("\"{n}\"")), None => p });
            continue;
        }
        if let Some(file) = &n.within {
            let p = wrong(n.at, format!("no function, type or other symbol \"{name}\" is in \"{file}\""));
            out.push(match nearest(name, all.iter().map(String::as_str)) { Some(n) => p.or(format!("\"{file}#{n}\"")), None => p });
            continue;
        }
        let p = wrong(n.at, format!("the project has no {} \"{name}\"", if path { "file or directory" } else { "function, type or other symbol" }));
        // The end of a path is what people remember.
        let tail = all.iter().find(|p| path && p.ends_with(&format!("/{name}"))).map(String::as_str);
        out.push(match tail.or_else(|| nearest(name.trim_end_matches('/'), all.iter().map(String::as_str))) { _ if !path && name.contains(['(', '$']) => wrong(n.at, "code stands in backticks, and a function that has it is a set").or(format!("(functions g where `{name}` in g)")), Some(n) => p.or(format!("\"{n}\"")), None if !path && !name.contains('*') => p.or(format!("`{name}($$$)` finds calls of what is not part of the project")), None => p });
    }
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
fn number(v: &Value) -> f64 { v.as_f64().or_else(|| v.as_array().and_then(|a| a.first()?.as_f64())).unwrap_or(f64::MIN) }
fn compare(a: &Value, b: &Value) -> Ordering { match (a, b) { (Value::String(a), Value::String(b)) => a.cmp(b), (Value::Bool(a), Value::Bool(b)) => a.cmp(b), _ => number(a).total_cmp(&number(b)) } }
/// `12`, or `[12, 15]` if it is only known to lie between them.
fn range(low: usize, high: usize) -> Value { if low == high { json!(low) } else { json!([low, high]) } }
pub fn date(t: i64) -> String {
    let z = t.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{m:02}-{:02}", yoe + era * 400 + (m <= 2) as i64, doy - (153 * mp + 2) / 5 + 1)
}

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
        return Ok(Table { columns: q.show.iter().map(|s| s.0.clone()).collect(), rows: v, sure, more, guesses: left, steps: got.steps, notes: remarks(q, w)?, found, since: None });
    } else { (groups(q, w, &rows, &mut paths)?, q.sort.iter().map(|s| s.1).collect()) };
    out.sort_by(|a, b| by(&a.2, &b.2, &sort));
    let more = out.len().saturating_sub(limit);
    out.truncate(limit);
    let sure = out.iter().map(|r| Sure::of(r.1)).collect();
    Ok(Table { columns: q.show.iter().map(|s| s.0.clone()).collect(), rows: out.into_iter().map(|r| r.0).collect(), sure, more, guesses: 0, steps: got.steps, notes: remarks(q, w)?, found: vec![], since: None })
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

/// What one thing leads to by the next, if by all of them.
fn near(db: &Database, i: u32, via: &[crate::plan::Source]) -> Result<Option<u32>> {
    let mut at = Some(i);
    for s in via { at = match at { Some(i) => fast::values(db, std::slice::from_ref(s), i)?.into_iter().find_map(|v| if let Val::Id(i) = v.0 { Some(i) } else { None }), None => None }; }
    Ok(at)
}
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
                let show = |v: &Val| match (v, sort) { (Val::Int(i), Sort::YesNo) => json!(*i != 0), (Val::Int(i), Sort::Date) => json!(date(*i)), (Val::Int(i), _) => json!(i), (Val::Text(t), _) => json!(t.to_string()), (Val::Id(i), _) => json!(w.thing(*i).label), (Val::Unknown, _) => json!(UNKNOWN) };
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
    for (i, k) in keys.into_iter().enumerate() { let id = Value::from(k.clone()).to_string(); let n = *at.entry(id).or_insert_with(|| { by.push((k, vec![])); by.len() - 1 }); by[n].1.push(i); }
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
            Col::Sum(c) => { let p = place(c); let n = v.iter().map(|i| number(&nums[*i][p]).max(0.0)).sum::<f64>() as i64; if v.iter().any(|i| nums[*i][p] == UNKNOWN) { json!(format!("at least {n}")) } else { json!(n) } }
            Col::Max(c) => { let p = place(c); if v.iter().any(|i| nums[*i][p] == UNKNOWN) { json!(UNKNOWN) } else { v.iter().map(|i| &nums[*i][p]).max_by(|a, b| compare(a, b)).cloned().unwrap_or(Value::Null) } }
            c => q.group.iter().position(|g| format!("{:?}", g.1) == format!("{c:?}")).map_or(Value::Null, |i| k[i].clone()),
        }
    };
    fn holds(h: &Having, value: &dyn Fn(&Col) -> Value) -> (bool, bool) {
        match h {
            Having::Is(c, op, n) => { let v = value(c); if v.as_str().is_some_and(|v| v == UNKNOWN || v.starts_with("at least ")) { return (false, true); } let (a, b) = match &v { Value::Array(x) => (x[0].as_i64().unwrap_or(0), x[1].as_i64().unwrap_or(0)), v => { let n = number(v) as i64; (n, n) } }; fast::between(*op, a, b, *n) }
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
