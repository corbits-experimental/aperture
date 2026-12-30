//! From a tree to a plan: what each word means here, and whether it fits.

use crate::plan::{Way, Cond, Op, Plan, Set, Source, Test};
use crate::relation::Val;
use crate::syntax::{Along, At, C, CondX, E, ExprX, How, Problem, Query, S, SetX, holes, wrong};
use crate::words::{Chain, Prop, Sort, Type, Verb, Words, proper, spelled};

/// A column of the result.
#[derive(Clone, Debug)]
pub enum Col {
    /// The thing in this position of a row.
    Thing(usize),
    /// What this leads to from there: functions, not only their names.
    Near { of: usize, via: Vec<Source> },
    /// Of the thing itself, or of what `via` leads to from it.
    Prop { of: usize, via: Vec<Source>, from: Vec<Source>, sort: Sort },
    Count(Set), List(Set),
    /// How many rows a group has, how many different things in one position,
    /// or a number added up or at its greatest.
    Rows, Different(usize), Sum(Box<Col>), Max(Box<Col>),
    Route,
}
#[derive(Clone, Debug)]
pub enum Having { Is(Col, Op, Val), Not(Box<Having>), And(Vec<Having>), Or(Vec<Having>) }
#[derive(Clone, Debug)]
pub struct Checked {
    pub plan: Plan,
    /// What each position of a row is called, and what it can be.
    pub items: Vec<(String, Vec<Type>)>,
    pub group: Vec<(String, Col)>, pub having: Option<Having>, pub sort: Vec<(Col, bool)>, pub limit: Option<u64>, pub show: Vec<(String, Col)>,
    pub at: Option<String>, pub new: Option<String>, pub gone: Option<String>,
    pub way: Option<Way>, /// Something is asked over any number of steps: `calls+`.
    pub steps: bool,
    /// Things named in quotes; a name that names nothing is a mistake.
    pub named: Vec<Name>,
}
/// Something in quotes, and where its like could be found.
#[derive(Clone, Debug)]
pub struct Name { pub at: At, pub text: String, /// Files too could stand here.
    pub files: bool, /// The file it is said to be in.
    pub within: Option<String>, /// The property that this is a value of.
    pub of: Option<String>, pub path: bool, pub set: Set, pub near: Vec<(String, Vec<(usize, Test)>, usize)> }
type P<T> = Result<T, Problem>;
struct Scope { name: Option<String>, id: String, types: Vec<Type>, /// What `$X` is in this code.
    holes: Vec<(String, Source)> }
struct Check<'a> { w: &'a Words,
    src: &'a str, now: i64, defs: Vec<(String, Vec<Type>)>, scope: Vec<Scope>, next: u32, named: Vec<Name>, bad: Vec<Problem>, holes: Vec<(String, String)>, way: Option<Way>, steps: bool }

/// `now` is the time that `90 days ago` counts from.
pub fn check(q: &Query, src: &str, w: &Words, now: i64) -> Result<Checked, Vec<Problem>> {
    let mut c = Check { w, src, now, defs: vec![], scope: vec![], next: 0, named: vec![], bad: vec![], holes: vec![], way: None, steps: false };
    let mut define = vec![];
    for (n, s, at) in &q.define {
        // What it is made of is known only after its first part is read.
        c.defs.push((n.clone(), vec![]));
        let r = c.set(s);
        c.defs.pop();
        match r { Ok((s, t)) => {
            if t.is_empty() { c.bad.push(wrong(*at, format!("`{n}` is defined only by itself"))); }
            c.defs.push((n.clone(), t)); define.push((n.clone(), s));
        } Err(e) => { c.bad.push(e); c.defs.push((n.clone(), vec!["anything"])); } }
    }
    let mut find = vec![];
    for (s, n) in &q.find {
        match c.set(s) {
            Ok((x, t)) => { let id = c.fresh(n.as_deref().unwrap_or("it")); find.push((id.clone(), x)); c.scope.push(Scope { name: n.clone(), id, types: t, holes: known(s) }); }
            Err(e) => { c.bad.push(e); let id = c.fresh("it"); c.scope.push(Scope { name: n.clone(), id, types: vec!["anything"], holes: vec![] }); }
        }
    }
    let keep = q.keep.as_ref().and_then(|k| match c.cond(k) { Ok(k) => Some(k), Err(e) => { c.bad.push(e); None } });
    macro_rules! ok { ($e:expr) => { match $e { Ok(x) => Some(x), Err(e) => { c.bad.push(e); None } } }; }
    let grouped = !q.group.is_empty();
    let group: Vec<(String, Col)> = q.group.iter().filter_map(|e| ok!(c.col(e, matches!(e.x, ExprX::Prop { .. })).map(|x| (c.title(e), x)))).collect();
    let having = q.having.as_ref().and_then(|h| if grouped { ok!(c.having(h)) } else { c.bad.push(wrong(h.at, "`having` needs `group by`; conditions on single things go to `where`")); None });
    let sort: Vec<(Col, bool)> = q.sort.iter().filter_map(|(e, d)| ok!(c.col(e, grouped)).map(|x| (x, *d))).collect();
    let mut show: Vec<(String, Col)> = q.show.iter().filter_map(|e| ok!(c.col(e, grouped).map(|x| (c.title(e), x)))).collect();
    // A number says nothing without what it is about, and a path is not the
    // name of what is in it. Whoever names the thing in any way is content.
    if !grouped && !show.is_empty() {
        let scope = &c.scope;
        let names = |i: usize| q.show.iter().zip(&show).any(|(e, (_, c))| match c {
            Col::Thing(j) => *j == i,
            Col::Prop { of, via, .. } => *of == i && via.is_empty() && (matches!(&e.x, ExprX::Prop { word, .. } if matches!(word.as_str(), "name" | "qname") || word == "path" && scope[i].types.iter().all(|t| matches!(*t, "file" | "directory")))),
            _ => false,
        });
        let about = |i: usize| scope[i].types.iter().any(|t| matches!(*t, "function" | "type" | "symbol" | "file" | "directory")) && show.iter().any(|(_, c)| matches!(c, Col::Prop { of, .. } | Col::Near { of, .. } if *of == i));
        let mut first: Vec<(String, Col)> = (0..q.find.len().min(c.scope.len())).filter(|i| about(*i) && !names(*i)).map(|i| (scope[i].name.clone().unwrap_or_else(|| scope[i].types.first().unwrap_or(&"it").to_string()), Col::Thing(i))).collect();
        first.append(&mut show);
        show = first;
    }
    if grouped {
        // In a group there are many things, so only what they share can be shown.
        for e in q.show.iter().chain(q.sort.iter().map(|s| &s.0)) {
            if matches!(e.x, ExprX::Prop { .. } | ExprX::Set(_)) && !q.group.contains(e) {
                // Only a number has a greatest.
                let more = if matches!(c.col(e, false), Ok(Col::Prop { sort: Sort::Number | Sort::Date, .. })) { format!("max({})   or   ", c.text(e.at)) } else { String::new() };
                c.bad.push(wrong(e.at, "a group has many of these; it can show what it is grouped by, `count`, `sum(…)` and `max(…)`").or(format!("{more}group by …, {}", c.text(e.at))));
            }
        }
        if show.is_empty() { show = group.clone(); show.push(("count".into(), Col::Rows)); }
    } else if show.is_empty() {
        for (i, s) in c.scope.iter().enumerate() {
            let name = s.name.clone().unwrap_or_else(|| s.types.first().unwrap_or(&"it").to_string());
            let beside = if let [t] = s.types[..] { w.beside.iter().find(|b| b.0 == t).map_or(&[][..], |b| b.1) } else { &[] };
            show.push((name.clone(), Col::Thing(i)));
            for p in beside { if let Ok((from, sort)) = c.prop(p, &s.types, None, At::default()) { show.push((format!("{name}.{p}"), Col::Prop { of: i, via: vec![], from, sort })); } }
        }
        if c.way.is_some() { show.push(("path".into(), Col::Route)); }
    }
    if let (Some(_), Some(_)) = (&q.new, &q.gone) { c.bad.push(wrong(At::default(), "a query is either `new since` or `gone since`")); }
    if grouped && (q.new.is_some() || q.gone.is_some()) { c.bad.push(wrong(q.group[0].at, "`new since` compares things, not groups")); }
    let plan = Plan { define, find, keep };
    if c.bad.is_empty() && let Err(e) = plan.check() { c.bad.push(wrong(At::default(), e.to_string().trim_start_matches("invalid: "))); }
    if !c.bad.is_empty() { return Err(c.bad); }
    let items = c.scope.into_iter().map(|s| (s.name.unwrap_or_else(|| "it".into()), s.types)).collect();
    Ok(Checked { plan, items, group, having, sort, limit: q.limit, show, at: q.at.clone(), new: q.new.clone(), gone: q.gone.clone(), way: c.way, steps: c.steps, named: c.named })
}

/// What `x.function` and `x.file` give, and what leads there.
/// A commit, say, stands in no file.
fn stands(t: &[Type], w: &str, at: At) -> P<()> { if t == ["directory"] || t.iter().any(|t| ["commit", "person"].contains(t)) { Err(wrong(at, format!("{} stands in no {w}", a(t)))) } else { Ok(()) } }
fn around(w: &str) -> (Type, &'static str) { if w == "file" { ("file", "aroundfile") } else { ("function", "aroundfunction") } }
/// Where `$hole` of `code` is written.
fn held(code: &str, of: &str, hole: &str) -> Source { Source { rel: "held".into(), key: 3, col: 4, with: vec![(0, Val::text(code)), (1, Val::text(of)), (2, Val::text(hole))] } }
/// Every `$X` that is known of a thing in this set.
fn known(s: &S) -> Vec<(String, Source)> {
    match &s.x {
        SetX::Code(c) => holes(c).into_iter().map(|h| (h.clone(), held(c, "", &h))).collect(),
        SetX::Part(of, c) => { let SetX::Code(c) = &c.x else { unreachable!() }; holes(c).into_iter().map(|h| (h.clone(), held(c, of, &h))).collect() }
        SetX::Where { set, .. } => known(set),
        _ => vec![],
    }
}

fn both(a: &[Type], b: &[Type]) -> Vec<Type> { a.iter().filter(|x| b.contains(x) || b.contains(&"anything")).copied().collect() }
fn merge(a: &mut Vec<Type>, b: &[Type]) { for x in b { if !a.contains(x) { a.push(x); } } }
fn a(t: &[Type]) -> String {
    let v: Vec<String> = t.iter().map(|t| format!("{} {t}", if t.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" }).replace("a code", "code")).collect();
    match &v[..] { [] => "nothing".into(), [x] => x.clone(), [x @ .., y] => format!("{} or {y}", x.join(", ")) }
}
/// The file and the name in `src/a.ts#Type.method`. A private member, `#x` or
/// `Type.#x`, has no file before it.
pub fn address<'a>(s: &'a str, w: &Words) -> Option<(&'a str, &'a str)> { s.split_once('#').filter(|(f, n)| w.is_path(f) && !n.is_empty() && !f.contains(['*', '?'])).map(|(f, n)| (f.trim_start_matches("./"), n)) }
fn path_test(s: &str) -> Test {
    let s = s.trim_start_matches("./");
    let dir = s.strip_suffix("/**").or(s.strip_suffix("/**/*")).unwrap_or(s).trim_end_matches('/');
    if dir.contains(['*', '?']) { Test::Like { glob: s.trim_end_matches('/').into(), path: true } } else { Test::Under(if dir == "." { "" } else { dir }.into()) }
}
/// Days since 1970 of a date in the Gregorian calendar.
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = y - (m <= 2) as i64;
    let era = y.div_euclid(400);
    let (yoe, doy) = (y - era * 400, (153 * ((m + 9) % 12) + 2) / 5 + d - 1);
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}
pub fn moment(s: &str, now: i64) -> Option<i64> {
    if let Some(r) = s.strip_suffix(" ago") {
        let (n, unit) = r.split_once(' ')?;
        let d = match unit.trim_end_matches('s') { "day" => 1, "week" => 7, "month" => 30, "year" => 365, _ => return None };
        return Some(now - n.parse::<i64>().ok()?.checked_mul(d * 86_400)?);
    }
    let v: Vec<i64> = s.split('-').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    let [y, m, d] = v[..] else { return None };
    ((1..=12).contains(&m) && (1..=31).contains(&d) && (1..=9999).contains(&y)).then(|| days(y, m, d) * 86_400)
}

impl Check<'_> {
    fn text(&self, a: At) -> &str { self.src.get(a.from..a.to).unwrap_or("").trim() }
    fn fresh(&mut self, n: &str) -> String { self.next += 1; format!("{n}#{}", self.next) }
    fn title(&self, e: &E) -> String { self.text(e.at).split_whitespace().collect::<Vec<_>>().join(" ") }
    /// Is it `anything`, and not a name that someone gave?
    fn anything(&self, s: &S) -> bool { matches!(&s.x, SetX::Word(w) if w == "anything") }
    fn var(&self, w: &str) -> Option<&Scope> { self.scope.iter().rev().find(|s| s.name.as_deref() == Some(w) || s.id == w) }

    /// What `set` is where one of `want` is needed: itself, what it holds, or
    /// the function that a piece of code names.
    fn fit(&self, set: Set, have: &[Type], want: &[Type], at: At, what: &str) -> P<(Set, Vec<Type>)> {
        let ok = both(have, want);
        if !ok.is_empty() || have.contains(&"anything") || want.contains(&"anything") || have.is_empty() { return Ok((set, if ok.is_empty() { want.to_vec() } else { ok })); }
        let mut out: Option<Set> = None;
        let mut gives = vec![];
        for h in self.w.holds.iter().filter(|h| have.contains(&h.of) && want.contains(&h.gives)) {
            let s = set.clone().step(h.rel);
            out = Some(match out { Some(o) => o.or(s), None => s });
            merge(&mut gives, &[h.gives]);
        }
        if let Some(o) = out { return Ok((o, gives)); }
        let e = wrong(at, format!("{what} needs {}, and this is {}", a(want), a(have)));
        Err(if have == ["code"] && want.contains(&"function") { e.or(format!("(functions g where {} in g)", self.text(at))) } else { e })
    }

    fn navigation(&self,t:&[Type],w:&str,at:At)->P<(Type,&'static str)>{
        if let Some(e)=self.w.endpoint(t,w){return Ok((e.target,e.rel));}
        if !matches!(w,"function"|"file") || t.iter().any(|k|k.starts_with("assertion:")){return Err(wrong(at,format!("no endpoint named `{w}` on {}",a(t))));}
        stands(t,w,at)?;
        Ok(around(w))
    }
    fn set(&mut self, s: &S) -> P<(Set, Vec<Type>)> {
        Ok(match &s.x {
            SetX::Word(w) => {
                if let Some(v) = self.var(w) { return Ok((Set::Var(v.id.clone()), v.types.clone())); }
                if let Some(d) = self.defs.iter().rev().find(|d| d.0 == *w) { return Ok((Set::Name(w.clone()), d.1.clone())); }
                match self.w.kinds_of(w) { Some(k) => k, None if matches!(w.as_str(), "entry" | "exit") => return Err(self.later("execution", s.at)), None => return Err(wrong(s.at, format!("nothing is called `{w}` here"))) }
            }
            SetX::Text(t) => self.quoted(t, s.at)?,
            SetX::Code(c) => (self.tied(Set::from("code", vec![(0, Test::Is(Val::text(c)))], 1), c, "", s.at)?, vec!["code"]),
            SetX::Part(h, of) => {
                let SetX::Code(c) = &of.x else { unreachable!() };
                let there = holes(c);
                if !there.contains(h) { return Err(wrong(s.at, format!("the code has no part `${h}`{}", if there.is_empty() { String::new() } else { format!("; it has {}", there.iter().map(|x| format!("${x}")).collect::<Vec<_>>().join(", ")) }))); }
                (self.tied(Set::from("part", vec![(0, Test::Is(Val::text(c))), (1, Test::Is(Val::text(h)))], 2), c, h, s.at)?, vec!["part", "code"])
            }
            SetX::Around(of, w) => {
                let (x, t) = self.set(of)?;
                let (target,rel)=self.navigation(&t,w,s.at)?;
                (x.step(rel), vec![target])
            }
            SetX::Or(v) => {
                let (mut out, mut t) = self.set(&v[0])?;
                // What a definition through itself holds is known from here on.
                if self.scope.is_empty() && let Some(d) = self.defs.last_mut() && d.1.is_empty() { d.1 = t.clone(); }
                for x in &v[1..] { let (y, u) = self.set(x)?; out = out.or(y); merge(&mut t, &u); }
                (out, t)
            }
            SetX::Where { set, name, cond } => {
                let (x, t) = self.set(set)?;
                let Some(c) = cond else { return Ok((x, t)) };
                let id = self.fresh(&format!("({}", name.as_deref().unwrap_or("")));
                self.scope.push(Scope { name: name.clone(), id: id.clone(), types: t.clone(), holes: known(set) });
                let c = self.cond(c);
                self.scope.pop();
                (x.filter(&id, c?), t)
            }
            SetX::Path { along, from, to, avoid } => {
                let (way, all, of, _) = self.path(*along, from, to, avoid.as_deref(), s.at)?;
                if self.way.is_none() && self.scope.is_empty() { self.way = Some(way); }
                (all, of)
            }
        })
    }
    fn later(&self, what: &str, at: At) -> Problem {
        let works = self.w.along.iter().map(|a| format!("`{} path`", a.word)).collect::<Vec<_>>().join(", ");
        wrong(at, format!("{what} paths are not available yet{}{}", self.w.later.iter().find(|l| l.0 == what).map_or(String::new(), |l| format!(": {}", l.1)), if works.is_empty() { String::new() } else { format!("; there is {works}") }))
    }
    /// How the path goes, the things in `to` that end one, their types, and
    /// what must hold of its two ends for there to be one, if that is less work
    /// to find out.
    fn path(&mut self, along: Along, from: &S, to: &S, avoid: Option<&S>, at: At) -> P<(Way, Set, Vec<Type>, Option<Cond>)> {
        let Some(way) = self.w.along.iter().find(|a| a.word == along.word()) else { return Err(self.later(along.word(), at)) };
        let mut one = |s: &S| -> P<(Set, Vec<Type>)> { let (x, t) = self.set(s)?; self.fit(x, &t, way.of, s.at, &format!("{} {} path", if along.word().starts_with('e') { "an" } else { "a" }, along.word())).map_err(|e| match &s.x { SetX::Text(n) if way.of.contains(&"code") && e.instead.is_none() => e.or(format!("`{}`", if n.contains('(') { n.clone() } else { format!("{n}($$$)") })), _ => e }) };
        let (a, (b, of)) = (one(from)?.0, one(to)?);
        let c = avoid.map(one).transpose()?.map(|c| c.0);
        let reach = |of: Set, rel: &str, start: bool, avoid: Option<Set>| Set::Reach { of: of.into(), rel: rel.into(), back: false, start, avoid: avoid.map(Box::new) };
        let Some(s) = way.steps else {
            let all = reach(a.clone(), way.rel, way.rests, c.clone()).and(b);
            return Ok((Way { rel: way.rel.into(), rests: way.rests, from: a, avoid: c, end: None, guess: None }, all, of, None));
        };
        // With one end given, the rest is looked for only where a path can go.
        let given = |x: &Set| match x { Set::Var(v) if !self.scope.iter().any(|x| x.id == *v && x.types.iter().any(|t| s.near.is_some_and(|n| n.all.iter().any(|(k, _)| k == t)))) => Some(v.clone()), _ => None };
        let (va, vb) = (given(&a), given(&b));
        let (mut a, mut b, mut c, mut both) = (a, b, c, None);
        if let (Some(near), Some(v)) = (s.near, va.clone().or(vb.clone())) {
            let link = |x: &str| Cond::Link { var: x.into(), rel: near.any.into(), back: true, to: Set::Var(v.clone()).into() };
            if let (Some(a), Some(b)) = (&va, &vb) { if a != b { both = Some(Cond::Link { var: b.clone(), rel: near.any.into(), back: true, to: Set::Var(a.clone()).into() }); } }
            let mut close = |x: Set| self.close(x, near, &v, &link);
            if va.is_none() { a = close(a); }
            if vb.is_none() { b = close(b); }
            c = c.map(&mut close);
        }
        // Of all steps, those that stand on what is avoided.
        let shut = c.map(|c| reach(a.clone().step(s.enter_loose), s.loose, true, None).with(1, s.stands, false, Some(c.step(s.covers))));
        let start = match &shut { Some(x) if way.rests => a.step(s.enter).except(x.clone()), _ => a.step(s.enter) };
        let all = b.with(1, s.takes, false, Some(reach(start.clone(), way.rel, way.rests, shut.clone()).step(s.stands)));
        Ok((Way { rel: way.rel.into(), rests: way.rests, from: start, avoid: shut, end: Some((s.stands, s.takes)), guess: s.guess }, all, of, both))
    }
    /// Those of a set that a path from or to `v` can come by.
    fn close(&mut self, x: Set, near: crate::words::Near, v: &str, link: &dyn Fn(&str) -> Cond) -> Set {
        if let Some((_, rel)) = near.all.iter().find(|(k, _)| self.w.kind(k).is_some_and(|k| k.set == x)) { return Set::Var(v.into()).step(rel); }
        match x {
            Set::Either(a, b) => self.close(*a, near, v, link).or(self.close(*b, near, v, link)),
            Set::Var(_) => x,
            x => { let id = self.fresh("(near"); x.filter(&id, link(&id)) }
        }
    }
    /// Code in which each `$X` is the same as in what has a name here. `of` is
    /// the part that is taken from it.
    fn tied(&mut self, set: Set, code: &str, of: &str, at: At) -> P<Set> {
        if code.is_empty() { return Err(wrong(at, "there is no code here")); }
        let id = self.fresh("(code");
        let mut all = vec![];
        for h in holes(code) {
            if let Some((v, there)) = self.scope.iter().rev().find_map(|s| Some((s.id.clone(), s.holes.iter().find(|x| x.0 == h)?.1.clone()))) {
                all.push(Cond::Compare((id.clone(), vec![held(code, of, &h)]), Op::Eq, (v, vec![there]), 0));
                continue;
            }
            if let Some(o) = self.holes.iter().find(|x| x.0 == h && x.1 != code) { return Err(wrong(at, format!("`${h}` is also in `{}`; that both are the same can be said only of code with a name", o.1)).or(format!("find `{}` x, `{code}` y   and then speak of x and y", o.1))); }
            self.holes.push((h, code.into()));
        }
        Ok(match all.len() { 0 => set, 1 => set.filter(&id, all.pop().unwrap()), _ => set.filter(&id, Cond::And(all)) })
    }
    fn quoted(&mut self, t: &str, at: At) -> P<(Set, Vec<Type>)> {
        if t.is_empty() { return Err(wrong(at, "an empty name names nothing")); }
        if let Some((file, name)) = address(t, self.w) { return self.addressed(file, name, at); }
        let of: Vec<_> = self.w.named.iter().filter(|n| (n.fits)(self.w, t)).collect();
        let path = of.iter().any(|n| n.path);
        let p = if path { t.trim_start_matches("./").trim_end_matches('/') } else { t };
        let test = if p.contains(['*', '?']) && (path || p.contains('*')) { Test::Like { glob: p.into(), path } } else { Test::Is(Val::text(p)) };
        let mut types = vec![];
        let mut set: Option<Set> = None;
        for n in &of {
            merge(&mut types, n.gives);
            for c in n.cols { let s = Set::from(n.rel, n.with.iter().cloned().chain([(*c, test.clone())]).collect(), 0); set = Some(match set { Some(o) => o.or(s), None => s }); }
        }
        let set = set.ok_or_else(|| wrong(at, "nothing here goes by a name in quotes"))?;
        self.name(t, at, path, set.clone());
        Ok((set, types))
    }
    /// `"src/a.ts#Type.method"`, as every command takes it.
    fn addressed(&mut self, file: &str, name: &str, at: At) -> P<(Set, Vec<Type>)> {
        let (mut types, mut set, mut near) = (vec![], None::<Set>, vec![]);
        for n in self.w.named.iter() {
            let Some(place) = n.place else { continue };
            merge(&mut types, n.gives);
            let there: Vec<_> = n.with.iter().cloned().chain([(place, Test::Is(Val::text(file)))]).collect();
            for c in n.there { let s = Set::from(n.rel, there.iter().cloned().chain([(*c, Test::Is(Val::text(name)))]).collect(), 0); set = Some(match set { Some(o) => o.or(s), None => s }); near.push((n.rel.to_string(), there.clone(), *c)); }
        }
        let set = set.ok_or_else(|| wrong(at, "nothing here goes by a name in quotes"))?;
        self.named.push(Name { at, files: false, of: None, text: name.into(), within: Some(file.into()), path: false, set: set.clone(), near });
        Ok((set, types))
    }
    fn name(&mut self, t: &str, at: At, path: bool, set: Set) {
        let near = self.w.named.iter().filter(|n| n.path == path).map(|n| (n.rel.to_string(), n.with.clone(), n.cols[0])).collect();
        self.named.push(Name { at, files: false, of: None, text: t.into(), within: None, path, set, near });
    }

    fn cond(&mut self, c: &C) -> P<Cond> {
        Ok(match &c.x {
            CondX::And(v) | CondX::Or(v) => {
                // Each mistake here stands alone.
                let mut out = vec![];
                for x in v { match self.cond(x) { Ok(Cond::And(v)) if matches!(c.x, CondX::And(_)) => out.extend(v), Ok(c) => out.push(c), Err(e) => self.bad.push(e) } }
                if matches!(c.x, CondX::And(_)) { Cond::And(out) } else { Cond::Or(out) }
            }
            CondX::Not(c) => Cond::Not(self.cond(c)?.into()),
            CondX::Path { along, from, to, avoid } => {
                let (_, all, _, near) = self.path(*along, from, to, avoid.as_ref(), c.at)?;
                let c = Cond::Some(all.into());
                match near { Some(n) => Cond::And(vec![n, c]), None => c }
            }
            CondX::Is(s, How::Verb(w, many), o) => self.verb(s, w, *many, o, c.at)?,
            CondX::Is(S{x:SetX::Around(base,field),..},How::Same,other) if matches!(&base.x,SetX::Word(n) if self.var(n).is_some_and(|s|self.w.endpoint(&s.types,field).is_some()))=>{
                let (x,t)=self.set(base)?;
                let edge=self.w.endpoint(&t,field).unwrap();
                let (y,u)=self.set(other)?;
                if !u.contains(&edge.target) || (matches!(y, Set::Var(_)) && u.iter().any(|t| *t != edge.target)) {
                    return Err(wrong(other.at, format!("`{field}` requires a {} endpoint", edge.target)));
                }
                let verb=Verb::new(edge.word,&[],&[],edge.rel);
                self.joined(&verb,None,Some(x),Some(y))
            }
            CondX::Is(s, how, o) => self.about(s, c.at, |m, v, t| m.is(v, t, how, o, c.at))?,
            CondX::Since(s, w, rev) => self.about(s, c.at, |m, v, t| {
                let of: Vec<_> = m.w.since.iter().filter(|x| spelled(x.word, w)).collect();
                let Some(x) = of.iter().find(|x| !both(&t, x.of).is_empty() || t.contains(&"anything")) else { return Err(wrong(c.at, format!("since when it {w} is known of {}, not of {}", a(&of.iter().flat_map(|x| x.of.to_vec()).collect::<Vec<_>>()), a(&t)))) };
                let tests = [(0, Test::Is(Val::text(rev)))].into_iter().chain(x.tests.iter().cloned()).collect();
                Ok(Cond::In(v, Set::from(x.rel, tests, 1).into()))
            })?,
            CondX::Flag(s, w) => self.about(s, c.at, |m, v, t| {
                let (from, sort) = m.prop(w, &t, None, c.at)?;
                if let Sort::Endpoint(target) = sort { return Err(wrong(c.at, format!("compare `{w}` with a {target} using `=` or `!=`"))); }
                if sort != Sort::YesNo { return Err(wrong(c.at, format!("`{w}` is not a yes or no; compare it")).or(format!("{}.{w} {}", m.text(s.at), if matches!(sort, Sort::Number) { "> 0" } else { "= \"…\"" }))); }
                Ok(Cond::Test { var: v, from, test: Test::Is(Val::Int(1)) })
            })?,
            CondX::Like(e, glob) => {
                let ExprX::Prop { of, word, rev } = &e.x else { return Err(wrong(e.at, "only a property can be `like` something")) };
                self.about(of, e.at, |m, v, t| {
                    let (from, sort) = m.prop(word, &t, rev.as_deref(), e.at)?;
                    if !matches!(sort, Sort::Text | Sort::Path | Sort::Choice) { return Err(wrong(e.at, format!("`{word}` is not text"))); }
                    Ok(Cond::Test { var: v, from, test: Test::Like { glob: if sort == Sort::Path { glob.replace("**/", "*") } else { glob.clone() }, path: false } })
                })?
            }
            CondX::Compare(x, op, y) => self.compare(x, *op, y, c.at)?,
        })
    }
    /// A condition on the thing `s` stands for; on any of them if it is a set.
    fn about(&mut self, s: &S, _: At, f: impl FnOnce(&mut Self, String, Vec<Type>) -> P<Cond>) -> P<Cond> {
        let (x, t) = self.set(s)?;
        if let Set::Var(v) = x { return f(self, v, t); }
        let id = self.fresh("(any");
        let c = f(self, id.clone(), t)?;
        Ok(Cond::Some(x.filter(&id, c).into()))
    }
    /// `s` does so to `o`, asked from whichever end is one thing.
    fn verb(&mut self, s: &S, w: &str, many: bool, o: &S, at: At) -> P<Cond> {
        self.steps |= many;
        let (any_s, any_o) = (self.anything(s), self.anything(o));
        if any_s && any_o { return Err(wrong(at, "this says nothing about anything that was found").or(format!("f {w} anything"))); }
        let all: Vec<&Verb> = self.w.verbs.iter().filter(|x| proper(x.word) == w).collect();
        // `anything` has the types of its kind, if any of these does so.
        let some = |of: &dyn Fn(&Verb) -> &'static [Type]| self.w.kinds_of("anything").map(|k| k.1).filter(|k| all.iter().any(|n| !both(k, of(n)).is_empty())).unwrap_or_default();
        let (mut x, mut t) = if any_s { (None, some(&|v| v.of)) } else { let (x, t) = self.set(s)?; (Some(x), t) };
        let (y, u) = if any_o { (None, some(&|v| v.to)) } else { let (y, u) = self.set(o)?; (Some(y), u) };
        if matches!(o.x, SetX::Text(_)) && all.iter().any(|v| v.chain.is_none() && v.to.contains(&"file")) && let Some(n) = self.named.last_mut() { n.files = true; }
        // `calls "src/db"`: anything in it.
        let place = |t: &[Type]| !t.is_empty() && t.iter().all(|t| ["file", "directory"].contains(t));
        let (y, u) = match y { Some(y) if !many && place(&u) && all.iter().filter(|v| v.chain.is_none()).all(|v| both(&u, v.to).is_empty()) => (Some(y.link("inside", true)), vec!["function", "type", "symbol"]), y => (y, u) };
        // Code that names a function does what the function does.
        for h in self.w.holds.iter().filter(|h| t.contains(&h.of)).collect::<Vec<_>>() { x = x.map(|x| x.clone().or(x.step(h.rel))); merge(&mut t, &[h.gives]); }
        // See `Verb`: some are only for what surely is of their types.
        let within = |have: &[Type], these: &[Type]| !have.is_empty() && have.iter().all(|x| these.contains(x));
        let surely = |have: &[Type], these: &[Type], of: &dyn Fn(&Verb) -> &'static [Type]| within(have, these) || !all.iter().any(|o| o.chain.is_none() && of(o).len() > these.len() && these.iter().all(|x| of(o).contains(x)));
        let fits = |have: &[Type], these: &[Type]| have.is_empty() || have.contains(&"anything") || !both(have, these).is_empty();
        let doers: Vec<&&Verb> = all.iter().filter(|n| fits(&t, n.of) && (many || n.chain.is_none())).collect();
        if doers.is_empty() {
            let mut want = vec![];
            for n in all.iter().filter(|n| many || n.chain.is_none()) { merge(&mut want, n.of); }
            let e = wrong(at, format!("`{w}` is said of {}, and this is {}", a(&want), a(&t)));
            return Err(if t.contains(&"code") && want.contains(&"function") { e.or(format!("(functions g where {} in g) {w} {}", self.text(s.at), self.text(o.at))) } else { e });
        }
        let (mut out, mut why, mut leads) = (vec![], None, false);
        for n in doers {
            // A chain of links that lead from one sort of thing to another
            // would end after the first.
            let chain = match (many, n.chain) {
                (false, _) if surely(&t, n.of, &|v| v.of) && surely(&u, n.to, &|v| v.to) => None,
                (true, Some(c)) if c.last.is_none() || within(&t, n.of) => Some(c),
                (true, None) if !both(n.of, n.to).is_empty() => Some(Chain::default()),
                _ => continue,
            };
            leads = true;
            let y = match &y { None => None, Some(y) => match self.fit(y.clone(), &u, n.to, o.at, &format!("`{w}`")) { Ok(y) => Some(y.0), Err(e) => { why.get_or_insert(e); continue } } };
            let c = self.joined(n, chain, x.clone(), y);
            if !out.contains(&c) { out.push(c); }
        }
        match out.len() {
            0 if u == ["code"] && many => Err(wrong(o.at, format!("`{w}` needs something of the project, and this is code")).or(if matches!(o.x, SetX::Word(_)) { format!("{} {w}+ {}.function", self.text(s.at), self.text(o.at)) } else { format!("{} {w}+ (functions h where {} in h)", self.text(s.at), self.text(o.at)) })),
            0 if u == ["code"] => Err(wrong(o.at, format!("`{w}` needs something of the project, and this is code")).or(if t == ["call"] { format!("find {} x", self.text(o.at)) } else { format!("{} in {}", self.text(o.at), self.text(s.at)) })),
            0 if !leads && many => Err(wrong(at, format!("`{w}` does not lead from one to the next, so there is no `{w}+`")).or(format!("{} {w} {}", self.text(s.at), self.text(o.at)))),
            0 => Err(why.unwrap_or_else(|| wrong(at, format!("`{w}` does not fit here")))), 1 => Ok(out.pop().unwrap()), _ => Ok(Cond::Or(out)),
        }
    }
    /// One verb between these ends; none is anything at all.
    fn joined(&self, n: &Verb, chain: Option<Chain>, x: Option<Set>, y: Option<Set>) -> Cond {
        let Chain { rel: through, first, last } = chain.unwrap_or_default();
        let rel = if through.is_empty() { n.rel } else { through };
        // A link at an end that itself is one of those counted is enough.
        let start = first.is_some_and(|f| f.1) || last.is_some_and(|l| l.1);
        let go = |s: Set, back: bool| if chain.is_some() { s.links(rel, back, start) } else { s.link(rel, back) };
        // Everything that does so to these, and everything they do so to.
        let doers = |y: Set| { let far = go(match first { Some(f) => y.link(f.0, true), None => y }, !n.back); match last { Some((l, step)) => far.link(l, step), None => far } };
        let done = |x: Set| { let far = go(match last { Some((l, step)) => x.link(l, !step), None => x }, n.back); match first { Some((f, _)) => far.link(f, false), None => far } };
        let at = |s: &Set| if let Set::Var(v) = s { self.scope.iter().position(|s| s.id == *v) } else { None };
        match (x, y) {
            (None, None) => unreachable!("refused before"),
            (None, Some(y)) => Cond::Some(doers(y).into()),
            (Some(x), None) => Cond::Some(done(x).into()),
            // Of two things that of the row or set at hand, so that it leads
            // to few at once.
            (Some(x), Some(y)) => match (&x, &y) {
                (_, Set::Var(var)) if at(&y) > at(&x) => if chain.is_some() { Cond::In(var.clone(), done(x.clone()).into()) } else { Cond::Link { var: var.clone(), rel: rel.into(), back: !n.back, to: x.clone().into() } },
                (Set::Var(var), _) => if chain.is_some() { Cond::In(var.clone(), doers(y.clone()).into()) } else { Cond::Link { var: var.clone(), rel: rel.into(), back: n.back, to: y.clone().into() } },
                _ => Cond::Some(x.and(doers(y)).into()),
            },
        }
    }
    fn is(&mut self, v: String, t: Vec<Type>, how: &How, o: &S, at: At) -> P<Cond> {
        if let (How::In, SetX::Text(p)) = (how, &o.x) {
            let place = self.prop("path", &t, None, at).map(|(from, _)| Cond::Test { var: v.clone(), from, test: path_test(p) }).map_err(|_| wrong(at, format!("{} has no place among the files", a(&t))))?;
            let mut there = self.w.named.iter().find(|n| n.path).map(|n| Set::from(n.rel, n.with.iter().cloned().chain([(n.cols[0], path_test(p))]).collect(), 0));
            // `"src"` may be a directory, or the name of what it stands in.
            let mut all = vec![place];
            if !self.w.is_path(p) && !p.contains(['*', '?']) && self.w.named.iter().any(|n| !n.path && (n.fits)(self.w, p)) {
                let named = self.named.len();
                let (x, u) = self.quoted(p, o.at)?;
                self.named.truncate(named);
                all.extend(self.within(&v, &t, &x, &u, false));
                there = Some(match there { Some(s) => s.or(x), None => x });
            }
            if let Some(set) = there { self.name(p, o.at, true, set); }
            return Ok(if all.len() == 1 { all.pop().unwrap() } else { Cond::Or(all) });
        }
        let (x, u) = self.set(o)?;
        let same = !both(&t, &u).is_empty() || t.contains(&"anything") || u.contains(&"anything");
        // Code that names a function stands for it.
        let named: Vec<Cond> = self.w.holds.iter().filter(|h| u.contains(&h.of) && t.contains(&h.gives)).map(|h| Cond::In(v.clone(), x.clone().step(h.rel).into())).collect();
        if how == &How::Same && let Some(c) = named.first() { return Ok(c.clone()); }
        if how == &How::Same { return if same { Ok(Cond::In(v, x.into())) } else { Err(wrong(at, format!("{} can never be {}", a(&t), a(&u)))) }; }
        // In one thing, or in all of a sort, is within it; in a set is one of
        // it. Code may be either.
        let whole = matches!(x, Set::Var(_)) || matches!(&o.x, SetX::Word(w) if self.w.only(w));
        let mut out: Vec<Cond> = if same && !whole { vec![Cond::In(v.clone(), x.clone().into())] } else { vec![] };
        out.extend(named);
        out.extend(self.within(&v, &t, &x, &u, same && !whole));
        match out.len() { 0 => Err(wrong(at, format!("{} cannot be in {}", a(&t), a(&u)))), 1 => Ok(out.pop().unwrap()), _ => Ok(Cond::Or(out)) }
    }
    /// Ways to stand inside one of these; `nests` if only code can.
    fn within(&self, v: &str, t: &[Type], x: &Set, u: &[Type], nests: bool) -> Vec<Cond> {
        let fits = |a: &[Type], b: &[Type]| a.is_empty() || a.contains(&"anything") || !both(a, b).is_empty();
        let mut out = vec![];
        for w in self.w.within.iter().filter(|w| fits(t, w.of) && fits(u, w.gives) && (w.nests || !nests)) { let c = Cond::Link { var: v.into(), rel: w.rel.into(), back: false, to: x.clone().into() }; if !out.contains(&c) { out.push(c); } }
        out
    }
    fn prop(&self, w: &str, t: &[Type], rev: Option<&str>, at: At) -> P<(Vec<Source>, Sort)> {
        let all: Vec<&Prop> = self.w.props.iter().filter(|p| spelled(p.word, w)).collect();
        let here: Vec<&&Prop> = all.iter().filter(|p| !both(t, p.of).is_empty() || t.contains(&"anything") || t.is_empty()).collect();
        let Some(first) = here.first() else {
            let mut want = vec![];
            for p in &all { merge(&mut want, p.of); }
            let has: Vec<&str> = self.w.props.iter().filter(|p| !both(t, p.of).is_empty()).map(|p| proper(p.word)).collect();
            let e = wrong(at, format!("`{w}` is known of {}, not of {}, which has {}", a(&want), a(t), has.join(", ")));
            return Err(if t.contains(&"code") && want.contains(&"function") { e.or(format!("find functions g where … in g   and then   g.{w}")) } else if want.len() == 1 && let Some(k) = self.w.kinds.iter().find(|k| k.gives == want[0] && self.w.only(proper(k.word))) { e.or(format!("find {} x   and then   x.{w}", proper(k.word))) } else { e });
        };
        let sort = self.w.property_sort(first);
        let mut from: Vec<Source> = vec![];
        for p in &here {
            let other = self.w.property_sort(p);
            if sort != other && matches!((sort, other), (Sort::Endpoint(_), _) | (_, Sort::Endpoint(_))) {
                return Err(wrong(at, format!("`{w}` has incompatible endpoint types; specify a single kind")));
            }
            let s = match rev {
                None => p.from.clone(),
                Some(r) => { let Some((s, c)) = &p.old else { return Err(wrong(at, format!("the old value of `{w}` is not kept; only that of {}", self.w.props.iter().filter(|p| p.old.is_some()).map(|p| proper(p.word)).collect::<Vec<_>>().join(", ")))) }; let mut s = s.clone(); s.with.push((*c, Val::text(r))); s }
            };
            if !from.contains(&s) { from.push(s); }
        }
        Ok((from, sort))
    }
    fn compare(&mut self, x: &E, op: Op, y: &E, at: At) -> P<Cond> {
        if let ExprX::Count(s) = &x.x {
            let Some(s) = s else { return Err(wrong(x.at, "count what?").or("count(functions g where g calls f)")) };
            let ExprX::Number(n) = y.x else { return Err(wrong(y.at, "a count can only be compared with a number so far")) };
            self.own(s)?; return Ok(Cond::Count(self.set(s)?.0.into(), op, n));
        }
        if matches!(y.x, ExprX::Count(_)) { return self.compare(y, op.turned(), x, at); }
        // `f.lines at "main" + 25`
        let offset = matches!(y.x, ExprX::Plus(..));
        let (y, more) = if let ExprX::Plus(e, n) = &y.x { (&**e, *n) } else { (y, 0) };
        let (ExprX::Prop { of, word, rev }, y_) = (&x.x, &y.x) else {
            if matches!(y.x, ExprX::Prop { .. }) && !matches!(x.x, ExprX::Prop { .. } | ExprX::Set(_)) { return self.compare(y, op.turned(), x, at); }
            let e = wrong(x.at, "this is a thing, not a value; compare one of its properties");
            return Err(if matches!(x.x, ExprX::Set(_)) { e.or(format!("{}.name {} …", self.text(x.at), op.sign())) } else { e });
        };
        // Two functions of one name are two.
        let same = matches!(op, Op::Eq | Op::Ne) && word == "function" && rev.is_none() && matches!(y_, ExprX::Prop { word: w, rev: None, .. } if w == word);
        let whole = |f: (Vec<Source>, Sort)| if same && !matches!(f.1, Sort::Endpoint(_)) {
            (vec![Source::new(around("function").1, 1)], Sort::Endpoint("function"))
        } else { f };
        self.about(of, x.at, |m, v, t| {
            let (from, sort) = whole(m.prop(word, &t, rev.as_deref(), x.at)?);
            if let Sort::Endpoint(target) = sort
                && (!matches!(op, Op::Eq | Op::Ne) || !matches!(y_, ExprX::Prop { .. })) {
                return Err(wrong(at, format!("compare `{word}` with a {target} using `=` or `!=`")));
            }
            let test = |t: Val| if op == Op::Eq { Test::Is(t) } else { Test::Than(op, t) };
            let mismatch = |what: &str| wrong(y.at, format!("`{word}` is {}, and this is {what}", match sort { Sort::Number => "a number", Sort::YesNo => "a yes or no", Sort::Date => "a date", _ => "text" }));
            if offset && sort != Sort::Number { return Err(wrong(y.at, format!("`{word}` is no number, so nothing can be added to it"))); }
            let val = match (y_, sort) {
                (ExprX::Prop { of: o, word: w, rev: r }, _) => {
                    let (s, t) = m.set(o)?;
                    let (f, other) = whole(m.prop(w, &t, r.as_deref(), y.at)?);
                    let text = |s: Sort| matches!(s, Sort::Text | Sort::Path | Sort::Choice);
                    if other != sort && !(text(other) && text(sort)) {
                        return Err(wrong(at, format!("`{word}` and `{w}` cannot be compared")));
                    }
                    if matches!(o.x, SetX::Around(..)) {
                        let id = m.fresh("(other");
                        return Ok(Cond::Some(s.filter(&id, Cond::Compare((id.clone(), f), op.turned(), (v, from), -more)).into()));
                    }
                    let Set::Var(u) = s else { return Err(wrong(o.at, "only a named thing can stand on this side").or(format!("{} {} {}", m.text(y.at), op.turned().sign(), m.text(x.at)))) };
                    return Ok(Cond::Compare((v, from), op, (u, f), more));
                }
                (ExprX::Real(r), Sort::Number) => Val::Real(*r),
                (ExprX::Number(n), Sort::Number) => Val::Int(*n),
                (ExprX::Text(s), Sort::Date) => Val::Int(moment(s, m.now).ok_or_else(|| wrong(y.at, "this is not a date").or("\"2026-01-31\"   or   \"90 days ago\""))?),
                (ExprX::Text(s), Sort::Text | Sort::Path | Sort::Choice) => {
                    if s.contains('*') && matches!(op, Op::Eq | Op::Ne) { return Err(wrong(y.at, "`=` takes text as it is").or(format!("{}{} like \"{s}\"", if op == Op::Ne { "not " } else { "" }, m.text(x.at)))); }
                    // `c.name = "JSON.parse"` would quietly find nothing.
                    if word == "name" && s.contains('.') && t.iter().all(|t| matches!(*t, "call" | "function" | "type")) {
                        let e = wrong(y.at, "a name has no dot; what stands before it is not part of the name");
                        return Err(if t.iter().all(|t| *t == "call") { wrong(y.at, format!("a name has no dot; look for the code instead of a call: find `{s}($$$)` {}", m.text(x.at).trim_end_matches(".name"))) } else { e.or(format!("{}.qname = \"{s}\"", m.text(x.at).trim_end_matches(".name"))) });
                    }
                    if sort == Sort::Choice {
                        let with = |s: &Source| s.with.iter().map(|(c, v)| (*c, Test::Is(v.clone()))).collect::<Vec<_>>();
                        let one = |f: &Source| Set::from(&f.rel, with(f).into_iter().chain([(f.col, Test::Is(Val::text(s)))]).collect(), f.key);
                        if let Some(set) = from.iter().map(one).reduce(Set::or) { m.named.push(Name { files: false, at: y.at, of: Some(word.clone()), within: None, text: s.clone(), path: false, set, near: from.iter().map(|f| (f.rel.clone(), with(f), f.col)).collect() }); }
                    }
                    Val::text(if sort == Sort::Path { s.trim_start_matches("./").trim_end_matches('/') } else { s })
                }
                (ExprX::Number(_) | ExprX::Real(_), _) => return Err(mismatch("a number")), (ExprX::Text(_), _) => return Err(mismatch("text")),
                (ExprX::Set(s), _) => return Err(wrong(s.at, "this is a thing, not a value; compare with one of its properties").or(format!("{}.name", m.text(s.at)))),
                _ => return Err(wrong(y.at, "a value should stand here")),
            };
            Ok(Cond::Test { var: v, from, test: test(val) })
        })
    }

    /// `functions` alone, as a value of a row, is the same in every row.
    fn own(&self, s: &S) -> P<()> {
        let SetX::Word(w) = &s.x else { return Ok(()) };
        if self.var(w).is_some() || self.defs.iter().any(|d| d.0 == *w) || self.w.kind(w).is_none() { return Ok(()); }
        let me = self.scope.last().and_then(|s| s.name.as_deref()).unwrap_or("f");
        let g = ["g", "h", "x"].into_iter().find(|g| self.var(g).is_none()).unwrap_or("y");
        Err(wrong(s.at, format!("`{w}` alone means all in the project, the same for every row; say which")).or(format!("({w} {g} where {g} in {me})")))
    }
    fn position(&self, s: &S) -> P<usize> {
        let id = match &s.x {
            SetX::Word(w) => match self.var(w) { Some(v) => v.id.clone(), None => return Err(wrong(s.at, format!("`{w}` is not one thing of a row")).or(if self.w.kind(w).is_some() { format!("find …, {w} g where … in g   and then   g.…") } else { format!("find … {w}") })) },
            _ => return Err(wrong(s.at, "only a thing named in `find` can be shown so").or(format!("find …, {} x   and then   show x.…", self.text(s.at)))),
        };
        Ok(self.scope.iter().position(|s| s.id == id).unwrap())
    }
    fn col(&mut self, e: &E, grouped: bool) -> P<Col> {
        Ok(match &e.x {
            ExprX::Prop { of, word, rev } => {
                let (mut base, mut path) = (of, vec![]);
                while let SetX::Around(s, w) = &base.x { path.push(w); base = s; }
                let i = self.position(base)?;
                let mut types=self.scope[i].types.clone();
                let mut via=Vec::new();
                for w in path.into_iter().rev(){
                    let (target,rel)=self.navigation(&types,w,of.at)?;
                    via.push(Source::new(rel,1));
                    types=vec![target];
                }
                if let Some(end)=self.w.endpoint(&types,word) {
                    if rev.is_some(){return Err(wrong(e.at,"put the revision on the query"));}
                    via.push(Source::new(end.rel,1));
                    return Ok(Col::Near{of:i,via});
                }
                if grouped && word == "function" && rev.is_none() { via.push(Source::new(around(word).1, 1)); return Ok(Col::Near { of: i, via }); }
                let (from, sort) = self.prop(word, &types, rev.as_deref(), e.at)?;
                Col::Prop { of: i, via, from, sort }
            }
            ExprX::Count(None) => if grouped { Col::Rows } else { return Err(wrong(e.at, "`count` alone counts the rows of a group; how many there are in all is said with every answer. A `count(…)` that is to be sorted by or shown is written out there again").or("group by …   or   count(functions g where g calls f)")) },
            ExprX::Count(Some(s)) => {
                if grouped && matches!(&s.x, SetX::Word(w) if self.w.kind(w).is_some() && self.var(w).is_none()) { return Err(wrong(s.at, "the rows of a group are `count`, and different things in it `count(f)`").or("count")); }
                if grouped { return Ok(Col::Different(self.position(s).map_err(|e| { let e = wrong(e.at, "in a group, only things named in `find` can be counted"); if let SetX::Where { set, name: Some(n), .. } = &s.x { e.or(format!("find …, {} {n}   with its condition after `where`, and then   count({n})", self.text(set.at))) } else { e } })?)); }
                self.own(s)?; Col::Count(self.set(s)?.0)
            }
            ExprX::Sum(x) | ExprX::Max(x) => {
                if !grouped { return Err(wrong(e.at, "this adds up a group").or("group by …")); }
                let c = self.col(x, false)?;
                if !matches!(c, Col::Prop { sort: Sort::Number | Sort::Date, .. } | Col::Count(_)) { return Err(wrong(x.at, "this is not a number")); }
                if matches!(e.x, ExprX::Sum(_)) { Col::Sum(c.into()) } else { Col::Max(c.into()) }
            }
            ExprX::Set(s) => match { if !grouped { self.own(s)?; } self.set(s)?.0 } { Set::Var(v) => Col::Thing(self.scope.iter().position(|s| s.id == v).unwrap()), _ if grouped => return Err(wrong(e.at, "a group cannot show this")), x => Col::List(x) },
            ExprX::Route => Col::Route,
            _ => return Err(wrong(e.at, "this is the same in every row")),
        })
    }
    fn having(&mut self, c: &C) -> P<Having> {
        Ok(match &c.x {
            CondX::And(v) => Having::And(v.iter().map(|c| self.having(c)).collect::<P<_>>()?), CondX::Or(v) => Having::Or(v.iter().map(|c| self.having(c)).collect::<P<_>>()?), CondX::Not(c) => Having::Not(self.having(c)?.into()),
            CondX::Compare(x, op, E { x: ExprX::Number(n), .. }) if matches!(x.x, ExprX::Count(_) | ExprX::Sum(_) | ExprX::Max(_)) => Having::Is(self.col(x, true)?, *op, Val::Int(*n)),
            CondX::Compare(x, op, E { x: ExprX::Real(r), .. }) if matches!(x.x, ExprX::Sum(_) | ExprX::Max(_)) => Having::Is(self.col(x, true)?, *op, Val::Real(*r)),
            _ => return Err(wrong(c.at, "`having` is about whole groups").or("having count > 3   or, for single things, `where`")),
        })
    }
}
