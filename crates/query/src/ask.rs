//! The language as an analysis, so that it can be reached wherever analyses
//! are: `analyze ask`, over MCP, or from a report.

use crate::answer::{Sure, Table, World, answer, keys, named};
use crate::check::{Checked, check};
use crate::repair::Known;
use crate::syntax::{At, C, CondX, Problem, Query, parse, understand};
use crate::vocabulary::{Renames, Setting, Shown, Supplier, history::version, suppliers, words};
use crate::words::Words;
use aperture_model::*;
use aperture_module_api::*;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Clone)]
pub struct Ask { pub suppliers: Vec<Arc<dyn Supplier>> }
impl Ask {
    /// What is built in, and what the project adds.
    fn all(&self, cx: &AnalysisContext) -> Vec<Arc<dyn Supplier>> {
        let mut all = self.suppliers.clone();
        if !cx.config.facts.is_empty() { all.push(Arc::new(crate::vocabulary::declared::Declared(cx.config.facts.clone()))); }
        all
    }
}
impl Default for Ask { fn default() -> Self { Ask { suppliers: suppliers() } } }

const PAGE: &str = include_str!("language.md");
/// The language on one page, with the words of these suppliers.
pub fn page(w: &Words) -> String { crate::topics::plain(PAGE).replace("{WORDS}", w.help().trim_end()) }

/// Read a query, or explain what is wrong with it.
pub fn read(src: &str, w: &Words, now: i64) -> Result<Checked> { understood(src, w, now).map_err(|(t, v)| refused(&t, &v, w, now, &|_| vec![])) }
/// The query, or its mistakes with the text that they are in.
fn understood(src: &str, w: &Words, now: i64) -> std::result::Result<Checked, (String, Vec<Problem>)> {
    match parse(src, w) {
        Ok(q) => check(&q, src, w, now).map_err(|v| (src.to_string(), v)),
        // What we would write instead must hold as well; if it does not, that
        // matters more than how it was written.
        Err(v) => Err(understand(src, w).ok().map(|q| q.0.to_string()).and_then(|t| { let q = parse(&t, w).ok()?; Some((check(&q, &t, w, now).err()?, t)) }).map_or_else(|| (src.to_string(), v), |(v, t)| (t, v))),
    }
}
fn refused(t: &str, v: &[Problem], w: &Words, now: i64, known: Known) -> Error {
    let m = mended(v, t, w, now, known);
    let (say, whole) = m.split_once(&format!("\n\n{MENDED}")).map_or((&*m, String::new()), |x| (x.0, format!("\n\n{MENDED}{}", x.1)));
    // A name that the project lacks is no question of how to write it.
    let about = match v.iter().find(|p| !p.say.contains("the project has no")) { Some(p) => format!("\n\n{}", crate::topics::about(p, t, PAGE, w)), None => String::new() };
    Error::invalid(format!("this query cannot be run\n\n{say}{about}{whole}"))
}
/// The mistakes, and the query without them if that can be told.
fn mended(v: &[Problem], src: &str, w: &Words, now: i64, known: Known) -> String {
    let show = |v: &[Problem]| v.iter().map(|p| p.show(src)).collect::<Vec<_>>().join("\n\n");
    let whole = |p: &Problem| p.instead.as_ref().is_some_and(|i| i.starts_with("find ") || i.starts_with("define "));
    let fixed = v.first().and_then(|p| crate::repair::mend(src, p, w, now, known));
    match fixed {
        // All mistakes are gone from it, so that it stands once, at the end.
        Some(t) => format!("{}\n\n{MENDED}\n{t}", show(&v.iter().map(|p| Problem { instead: p.instead.clone().filter(|_| !whole(p)), say: p.say.split("; there are ").next().unwrap_or(&p.say).into(), at: p.at }).collect::<Vec<_>>())),
        // What there is instead is said below, for such a thing.
        None => show(&v.iter().map(|p| Problem { say: p.say.split("; there are ").next().unwrap_or(&p.say).into(), ..p.clone() }).collect::<Vec<_>>()),
    }
}
/// Stands before a query that was corrected.
const MENDED: &str = "If this is what you mean, run it:";
/// Whoever asks in plain words gets the parts of the language and the ready-made
/// answers that these words are about: an error of syntax would send them the
/// wrong way.
fn plain(cx: &AnalysisContext, src: &str, w: &Words) -> Option<Report> {
    if src.split(|c: char| !c.is_alphanumeric()).any(|w| w == "find" || w == "define") { return None; }
    let near = crate::topics::search(src, 2, PAGE, w);
    if near.is_empty() && src.split_whitespace().count() < 2 { return None; }
    let all: Vec<_> = cx.analyses.iter().map(|a| a.manifest()).filter(|m| m.id != cx.id).collect();
    let mut r = Report::new("Help", Shape::Table { columns: vec![], rows: vec![] });
    if let Some(t) = aperture_module_api::catalogue::commands(&all, src) { r = r.note(format!("Ready-made answers near it:\n{t}")); }
    for t in near { r = r.note(t); }
    Some(r.note(format!("A query starts with `find`, as in `find functions f where f.lines > 100`. `aperture ask \"TOPIC\"` explains one part of the language: {}. `aperture ask` alone explains all of it.", crate::topics::names().map(|n| n.trim_matches('`')).collect::<Vec<_>>().join(", "))))
}
/// What a query asks with words that the language does not have may be a
/// question that has its answer already: `f.duplicated`.
fn made_up(cx: &AnalysisContext, src: &str, w: &Words, e: Error) -> Error {
    // What stands in quotes or backticks belongs to the project.
    let mut open = None;
    let bare: String = src.chars().map(|c| match open { Some(o) => { if c == o { open = None; } ' ' } None if matches!(c, '"' | '`') => { open = Some(c); ' ' } None => c }).collect();
    let asked: Vec<&str> = bare.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|x| x.len() > 3 && !w.is_word(x) && !w.since.iter().any(|s| s.word.split(['|', ' ']).any(|y| y == *x)) && *x != "since" && !crate::syntax::GRAMMAR.contains(x)).collect();
    let all: Vec<_> = cx.analyses.iter().map(|a| a.manifest()).filter(|m| m.id != cx.id).collect();
    match aperture_module_api::catalogue::commands(&all, &asked.join(" ")) { Some(t) if !asked.is_empty() && !e.to_string().contains(MENDED) => Error::invalid(format!("{e}\n\nReady-made answers near it:\n{t}")), _ => e }
}
fn now() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) }

impl Ask {
    /// Do something with the facts of `rev`, or of now.
    fn at<T: Send + 'static>(&self, cx: &AnalysisContext, rev: Option<&str>, renamed: Option<Arc<Renames>>, commits: usize, now: i64, f: impl FnOnce(&dyn World) -> Result<T> + Send + 'static) -> Result<T> { self.at_with(cx, rev, renamed, commits, now, true, f) }
    fn at_with<T: Send + 'static>(&self, cx: &AnalysisContext, rev: Option<&str>, renamed: Option<Arc<Renames>>, commits: usize, now: i64, by_name: bool, f: impl FnOnce(&dyn World) -> Result<T> + Send + 'static) -> Result<T> {
        let all = self.all(cx);
        let there = move |cx: &AnalysisContext, history: bool| -> Result<T> {
            let mut s = Setting::new(cx, commits, now, history)?;
            s.by_name = by_name;
            let db = s.database(&all);
            f(&Shown { setting: &s, db, renamed })
        };
        let Some(rev) = rev else { return there(cx, true) };
        let id = version(&Setting::new(cx, commits, now, true)?, rev, false)?;
        aperture_core::past::at(cx, &id, move |old| there(old, false))
    }
    /// Reading and answering go down as deep as the query does, further than
    /// the caller's stack may reach.
    pub(crate) fn answer(&self, cx: &AnalysisContext, src: &str, limit: usize, commits: usize, places: bool) -> Result<Table> {
        let watch = cx.progress.within(cx.config.limits.of(&SECONDS), &format!("the query took more than {} s, as long as `{}` under [limits] allows, and was stopped", cx.config.limits.of(&SECONDS), SECONDS.name));
        let cx = &AnalysisContext { progress: &watch, params: cx.params.clone(), ..*cx };
        let stack = (2 << 20) + cx.config.limits.size(&crate::syntax::DEEP) * LEVEL;
        std::thread::scope(|s| {
            let t = std::thread::Builder::new().stack_size(stack).spawn_scoped(s, || self.answer_here(cx, src, limit, commits, places))?;
            t.join().unwrap_or_else(|p| std::panic::resume_unwind(p))
        })
    }
    fn answer_here(&self, cx: &AnalysisContext, src: &str, limit: usize, commits: usize, places: bool) -> Result<Table> {
        self.answered(cx, src, limit, commits, places).map_err(|e| self.bad_code(cx, src, commits, &e).unwrap_or(e))
    }
    /// Whether code is code is known only when it is looked for, as it depends on
    /// the languages of the project. Then too the query comes back whole.
    fn bad_code(&self, cx: &AnalysisContext, src: &str, commits: usize, e: &Error) -> Option<Error> {
        const BAD: &str = "is not valid code";
        let say = e.to_string();
        let code = say.split_once(&format!("` {BAD}"))?.0.split_once('`')?.1;
        let from = src.find(code)?;
        let v = vec![Problem { at: At { from, to: from + code.len() }, say: format!("this {}", say.split_once(BAD).map(|x| format!("{BAD}{}", x.1))?), instead: None }];
        let (w, src, now) = (Words { limits: cx.config.limits.clone(), ..words(&self.all(cx)) }, src.to_string(), now());
        self.at(cx, None, None, commits, now, move |there| Ok(refused(&src, &v, &w, now, &|q| match named(q, there) { Ok(v) if v.is_empty() => answer(q, there, None, None, 1, None, false).err().map(|e| Problem { at: At { from: 0, to: 0 }, say: e.to_string(), instead: None }).into_iter().collect(), Ok(v) => v, Err(_) => vec![] }))).ok()
    }
    fn answered(&self, cx: &AnalysisContext, src: &str, limit: usize, commits: usize, places: bool) -> Result<Table> {
        let now = now();
        let (limit, guesses) = if limit == 0 { (100, Some(cx.config.limits.size(&GUESSED))) } else { (limit, None) };
        let w = Arc::new(Words { limits: cx.config.limits.clone(), ..words(&self.all(cx)) });
        let q = understood(src, &w, now).map_err(|(t, v)| {
            // What is given back should run, so the project has to know the names in it.
            let (t2, v2, w2) = (t.clone(), v.clone(), w.clone());
            let e = self.at(cx, None, None, commits, now, move |there| Ok(refused(&t2, &v2, &w2, now, &|q| named(q, there).unwrap_or_default()))).unwrap_or_else(|_| refused(&t, &v, &w, now, &|_| vec![]));
            made_up(cx, src, &w, e)
        })?;
        if q.at.is_some() && q.gone.is_some() { return Err(Error::invalid("`gone since` compares with the project as it is now, so it cannot stand with `at`")); }
        let a = Asked { ask: self, cx, q, src, words: w, now, commits, limit, guesses, places };
        if a.q.gone.is_some() { return a.gone(); }
        let (mut t, told) = a.without_leaps(a.first()?)?;
        if t.rows.is_empty() && !places && a.q.new.is_none() && !told && let Some(why) = self.why_nothing(cx, src, &a.words, now, commits) { t.notes.insert(0, why); }
        Ok(t)
    }
    /// Which condition of a query that finds nothing is the one that does it:
    /// how many there are without each, or which fits nothing at all. It is
    /// said as far as it is known after some time, and never fails.
    fn why_nothing(&self, cx: &AnalysisContext, src: &str, w: &Words, now: i64, commits: usize) -> Option<String> {
        let seconds = cx.config.limits.of(&WHY);
        if seconds == 0 { return None; }
        let q = parse(src, w).ok()?;
        let CondX::And(parts) = &q.keep.as_ref()?.x else { return None };
        // Only the conditions count, not how the answer is shown.
        let with = |keep: Vec<C>| check(&Query { define: q.define.clone(), find: q.find.clone(), keep: Some(if keep.len() == 1 { keep[0].clone() } else { C { at: q.keep.as_ref().unwrap().at, x: CondX::And(keep) } }), at: q.at.clone(), ..Default::default() }, src, w, now).ok();
        let mut asked = vec![];
        for (i, _) in parts.iter().enumerate() { asked.push((i, true, with(parts.iter().enumerate().filter(|(j, _)| *j != i).map(|x| x.1.clone()).collect())?)); }
        for (i, p) in parts.iter().enumerate().filter(|_| parts.len() > 2) { asked.push((i, false, with(vec![p.clone()])?)); }
        let known: Arc<std::sync::Mutex<Vec<(usize, bool, usize)>>> = Default::default();
        let watch = cx.progress.within(seconds, "");
        let cx = AnalysisContext { progress: &watch, params: cx.params.clone(), ..*cx };
        let out = known.clone();
        let _ = self.at(&cx, q.at.as_deref(), None, commits, now, move |there| {
            for (i, without, c) in asked {
                // What fits nothing by itself matters only if no one condition does it.
                if !without && out.lock().unwrap().iter().any(|k| k.1 && k.2 > 0) { break; }
                let n = crate::fast::run(&c.plan, there.db())?.rows.len();
                out.lock().unwrap().push((i, without, n));
            }
            Ok(())
        });
        let known = std::mem::take(&mut *known.lock().unwrap());
        let said = |i: usize| src.get(parts[i].at.from..parts[i].at.to).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
        let one: Vec<String> = known.iter().filter(|k| k.1 && k.2 > 0).map(|k| format!("- {} without: {}", k.2, said(k.0))).collect();
        if !one.is_empty() { return Some(format!("With one condition less there would be:\n{}", one.join("\n"))); }
        // Of two conditions, the one that is left is the other by itself.
        let alone: Vec<String> = known.iter().filter(|k| k.2 == 0 && (!k.1 || parts.len() == 2)).map(|k| format!("- {}", said(if k.1 { 1 - k.0 } else { k.0 }))).collect();
        (!alone.is_empty()).then(|| format!("Nothing at all fits:\n{}", alone.join("\n")))
    }
}
/// A query that can be read, with what is needed to answer it.
struct Asked<'a, 'c> { ask: &'a Ask, cx: &'a AnalysisContext<'c>, q: Checked, src: &'a str, words: Arc<Words>, now: i64, commits: usize, limit: usize, guesses: Option<usize>, places: bool }
impl Asked<'_, '_> {
    /// Without `by_name`, calls that could not be linked lead nowhere.
    fn run<T: Send + 'static>(&self, rev: Option<&str>, renamed: Option<Arc<Renames>>, by_name: bool, f: impl FnOnce(&Checked, &dyn World) -> Result<T> + Send + 'static) -> Result<T> {
        let q = self.q.clone();
        self.ask.at_with(self.cx, rev, renamed, self.commits, self.now, by_name, move |w| f(&q, w))
    }
    fn renames(&self, rev: &str) -> Result<Option<Arc<Renames>>> { Ok(Some(Arc::new(Renames::since(self.cx, &version(&Setting::new(self.cx, self.commits, self.now, true)?, rev, false)?)?))) }
    /// Refuses names that the project does not have.
    fn known(&self) -> impl FnOnce(&Checked, &dyn World) -> Result<()> + Send + 'static {
        let (src, w, now) = (self.src.to_string(), self.words.clone(), self.now);
        move |q, there| {
            let bad = named(q, there)?;
            if bad.is_empty() { Ok(()) } else { Err(refused(&src, &bad, &w, now, &|q| named(q, there).unwrap_or_default())) }
        }
    }
    /// What `gone since` a revision was there, and is no longer.
    fn gone(&self) -> Result<Table> {
        let (rev, known, limit, guesses, places) = (self.q.gone.as_deref(), self.known(), self.limit, self.guesses, self.places);
        let now = self.run(None, None, true, keys)?;
        let t = self.run(rev, self.renames(rev.unwrap_or_default())?, true, move |q, w| { known(q, w)?; answer(q, w, Some(&now), None, limit, guesses, places) })?;
        Ok(Table { since: self.q.gone.clone(), ..t })
    }
    fn first(&self) -> Result<Table> {
        let (at, known, limit, guesses, places) = (self.q.at.as_deref(), self.known(), self.limit, self.guesses, self.places);
        let then = match &self.q.new { Some(rev) => Some(self.run(Some(rev), if at.is_none() { self.renames(rev)? } else { None }, true, keys)?), None => None };
        let t = self.run(at, None, true, move |q, w| { known(q, w)?; answer(q, w, then.as_ref(), None, limit, guesses, places) })?;
        let since = self.q.new.clone();
        // Guesses that need more than a name to be wrong are no noise.
        if t.guesses == 0 || since.is_some() { return Ok(Table { since, ..t }); }
        let near = self.run(at, None, false, keys)?;
        self.run(at, None, true, move |q, w| answer(q, w, None, Some(&near), limit, guesses, places))
    }
    /// A chain of calls that only names hold together is most likely none.
    /// One wrong step takes all with it that lies behind, so a limit of
    /// one's own does not bring them back for `calls+`. Tells also whether
    /// the answer now says that something was left out.
    fn without_leaps(&self, t: Table) -> Result<(Table, bool)> {
        let q = &self.q;
        let unsure = t.sure.iter().any(|s| *s != Sure::Yes);
        let steps = q.steps && q.way.is_none();
        let path = self.guesses.is_some() && q.limit.is_none() && q.way.as_ref().is_some_and(|y| y.guess.is_none());
        if q.new.is_some() || !(steps && (t.more + t.guesses > 0 || unsure) || path && unsure) { return Ok((t, false)); }
        let (at, limit) = (q.at.as_deref(), self.limit);
        let all = self.run(at, None, true, keys)?;
        let known = self.run(at, None, false, move |q, w| answer(q, w, None, None, limit, None, true))?;
        // Without the names, `not … calls …` may seem more certain than it is.
        let sure = if known.found.is_empty() { known.sure } else { known.found.iter().zip(&known.sure).map(|(f, s)| if *s == Sure::Yes && all.get(&f.things.iter().map(|t| t.1.key.clone()).collect::<Vec<_>>()) != Some(&true) { Sure::Possibly } else { *s }).collect() };
        let left = if q.group.is_empty() { all.len().saturating_sub(known.rows.len() + known.more) } else { 0 };
        let mut t = Table { since: t.since, sure, found: if self.places { known.found } else { vec![] }, ..known };
        if left > 0 && steps {
            t.notes.push(format!("{left} more would fit if calls that could not be linked meant any function of the same name. Over several steps that is mostly wrong, so they are left out; `calls` without `+` shows such calls, marked `possibly`."));
        } else if left > 0 {
            t.notes.push(format!("{} would be reached if calls that could not be linked meant any function of the same name. With `limit 1000` in the query those are shown too.", if t.rows.is_empty() { format!("No known calls lead there. {left}") } else { format!("These paths follow known calls. {left} more") }));
        }
        Ok((t, left > 0))
    }
}
/// Pairs of which each is there both ways round: seldom what was asked for.
fn both_ways(columns: &[String], rows: &[Vec<Value>]) -> Option<String> {
    let [a, b, ..] = columns else { return None };
    let all: std::collections::HashSet<(String, String)> = rows.iter().map(|r| (r[0].to_string(), r[1].to_string())).collect();
    let name = |c: &str| !c.is_empty() && c.chars().all(|c| c.is_alphanumeric() || c == '_');
    (!all.is_empty() && name(a) && name(b) && all.iter().all(|(x, y)| x != y && all.contains(&(y.clone(), x.clone())))).then(|| format!("Each pair is here twice, once each way round. For each pair once, add `and {a}.path < {b}.path`."))
}
pub(crate) const SECONDS: Limit = Limit::new("query_seconds", 0, "Seconds that one query may take, also as part of a report; 0 is no limit.").within(0, 1_000_000);
pub(crate) const GUESSED: Limit = Limit::new("guessed_rows", 20, "Rows of an answer that rest only on a name that is the same, if the question sets no limit itself.").within(0, 1_000_000);
pub(crate) const WHY: Limit = Limit::new("query_why_seconds", 5, "Seconds to spend on telling which condition of a query that finds nothing leaves nothing; 0 is not to tell.").within(0, 1_000_000);
/// Stack for one level of a query, more than a build without optimization takes.
const LEVEL: usize = 160 << 10;
/// `a → b? → c` in a row.
fn guessed_step(r: &Report) -> bool { matches!(&r.shape, Shape::Table { rows, .. } if rows.iter().flatten().any(|v| v.as_str().is_some_and(|s| s.contains("? → ") || s.contains(" → ") && s.ends_with('?')))) }
impl Analysis for Ask {
    fn manifest(&self) -> Manifest {
        Manifest::new("ask", "Answers a question in Aperture's own query language (experimental); without a query, explains the language").group("search").words("query,language,data flow,call path,chain of calls,any question,filter,longer than,more than")
            .param("query", "such as: find functions f where f.complexity > 15 and not tests calls+ f", "").about().param("explain", "also list the steps taken", false)
            .param("commits", "how much history to know", 1_000_000u64).param("limit", "rows, if the query sets no limit; 0 is 100, of which few rest only on a name that is the same", 0u64)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let src = cx.params.str("query");
        if src.trim().is_empty() { return Ok(Report::new("Query language", Shape::Table { columns: vec![], rows: vec![] }).note(page(&words(&self.all(cx))))); }
        if let Some(r) = plain(cx, src, &words(&self.all(cx))) { return Ok(r); }
        let limit = cx.params.usize("limit");
        let t = self.answer(cx, src, limit, cx.params.usize("commits"), false)?;
        // What came and went was perhaps only moved. Git does not read dates
        // the way a query does.
        let since = t.since.filter(|r| cx.vcs.is_some_and(|v| v.position(r).is_ok()));
        // Say what is a guess, but only if something is.
        let unsure = t.sure.iter().filter(|s| **s != Sure::Yes).count();
        let (mut columns, mut rows) = (t.columns, t.rows);
        let ranges = rows.iter().flatten().any(|v| matches!(v, Value::Array(a) if a.len() == 2 && a.iter().all(Value::is_number)));
        for v in rows.iter_mut().flatten() { *v = match v.take() { Value::Array(a) if a.len() == 2 && a.iter().all(Value::is_number) => json!(format!("{} to {}", a[0], a[1])), Value::Array(a) => json!(a.iter().map(|x| x.as_str().map_or(x.to_string(), str::to_string)).collect::<Vec<_>>().join(", ")), v => v }; }
        let twice = both_ways(&columns, &rows);
        if unsure > 0 { columns.push("certain".into()); for (r, s) in rows.iter_mut().zip(&t.sure) { r.push(json!(s.word())); } }
        let n = rows.len();
        let mut r = Report::new("Answer", Shape::Table { columns, rows });
        r.omitted = t.more as u64;
        if n == 0 { r = r.note("Nothing matches."); }
        if unsure > 0 { r = r.note(format!("{unsure} of these {n} rows are possible, but not certain: check them in the code before you rely on them.")); }
        if t.guesses > 0 { r = r.note(format!("{} more rows rest only on a name that is the same, and are left out. With `limit 1000` in the query they are shown too.", t.guesses)); }
        if unsure > 0 && guessed_step(&r) { r = r.note("A step with `?` is a guess. If it is wrong, there is no such path."); }
        for n in t.notes { r = r.note(n); }
        if let Some(p) = twice { r = r.note(p); }
        if ranges { r = r.note("`2 to 5` means: certainly 2, possibly up to 5."); }
        if n > 0 && let Some(rev) = &since { r = r.next("changed-symbols", &[("from", rev)], "shows what was moved, renamed or edited"); }
        if cx.params.bool("explain") { for s in &t.steps { r = r.note(format!("{}{} → {}{} ({:.1} ms)", "  ".repeat(s.depth), s.label, s.yes, if s.may > s.yes { format!(" to {}", s.may) } else { String::new() }, s.time.as_secs_f64() * 1000.0)); } }
        Ok(r)
    }
}
