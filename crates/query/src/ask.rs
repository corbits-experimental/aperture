//! The language as an analysis, so that it can be reached wherever analyses
//! are: `analyze ask`, over MCP, or from a report.

use crate::answer::{Sure, Table, World, answer, keys, named};
use crate::check::{Checked, check};
use crate::syntax::{Problem, parse, understand};
use crate::vocabulary::{Renames, Setting, Shown, Supplier, history::version, suppliers, words};
use crate::words::Words;
use aperture_model::*;
use aperture_module_api::*;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct Ask { pub suppliers: Vec<Arc<dyn Supplier>> }
impl Default for Ask { fn default() -> Self { Ask { suppliers: suppliers() } } }

const PAGE: &str = include_str!("language.md");
/// The language on one page, with the words of these suppliers.
pub fn page(w: &Words) -> String { PAGE.replace("{WORDS}", w.help().trim_end()) }

/// Read a query, or explain what is wrong with it.
pub fn read(src: &str, w: &Words, now: i64) -> Result<Checked> {
    let show = |v: &[Problem], src: &str| v.iter().map(|p| p.show(src)).collect::<Vec<_>>().join("\n\n");
    let refuse = |t: String| Error::invalid(format!("this query cannot be run\n\n{t}"));
    match parse(src, w) {
        Ok(q) => check(&q, src, w, now).map_err(|v| refuse(show(&v, src))),
        Err(v) => {
            // What we would write instead must hold as well; if it does not,
            // that matters more than how it was written.
            let ours = understand(src, w).ok().map(|q| q.0.to_string());
            let t = match ours.and_then(|t| { let q = parse(&t, w).ok()?; Some((check(&q, &t, w, now).err()?, t)) }) { Some((v, t)) => format!("{}\n\nThe whole query, as it is written here:\n{t}", show(&v, &t)), None => show(&v, src) };
            Err(refuse(t))
        }
    }
}
fn now() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) }

impl Ask {
    /// Do something with the facts of `rev`, or of now.
    fn at<T: Send + 'static>(&self, cx: &AnalysisContext, rev: Option<&str>, renamed: Option<Arc<Renames>>, commits: usize, now: i64, f: impl FnOnce(&dyn World) -> Result<T> + Send + 'static) -> Result<T> {
        let all = self.suppliers.clone();
        let there = move |cx: &AnalysisContext, history: bool| -> Result<T> {
            let s = Setting::new(cx, commits, now, history)?;
            let db = s.database(&all);
            f(&Shown { setting: &s, db, renamed })
        };
        let Some(rev) = rev else { return there(cx, true) };
        let Some(vcs) = cx.vcs else { return Err(Error::invalid("older versions need a Git repository")) };
        let id = version(&Setting::new(cx, commits, now, true)?, rev, false)?;
        // What decides how code is read, and the code.
        let wanted = |p: &str| cx.files.language(p).is_some() || matches!(p.rsplit(['/', '.']).next(), Some("json" | "toml" | "mod" | "work" | "cfg"));
        let list: Vec<(String, BlobId)> = vcs.files_at(&id)?.into_iter().filter(|(p, _)| wanted(p) && std::path::Path::new(p).components().all(|c| matches!(c, std::path::Component::Normal(_)))).collect();
        let text = vcs.blobs(&list.iter().map(|f| f.1).collect::<Vec<_>>())?;
        let files = list.into_iter().zip(text).filter_map(|((p, _), t)| Some((p, t?))).collect();
        let out: Arc<Mutex<Option<T>>> = Default::default();
        let to = out.clone();
        (cx.open)(files, Box::new(move |cx| { *to.lock().unwrap() = Some(there(cx, false)?); Ok(()) }))?;
        out.lock().unwrap().take().ok_or_else(|| Error::invalid("the older version gave no answer"))
    }
    /// Reading and answering go down as deep as the query does, further than
    /// the caller's stack may reach.
    pub(crate) fn answer(&self, cx: &AnalysisContext, src: &str, limit: usize, commits: usize, places: bool) -> Result<Table> {
        let stack = (2 << 20) + cx.config.limits.size(&crate::syntax::DEEP) * LEVEL;
        std::thread::scope(|s| {
            let t = std::thread::Builder::new().stack_size(stack).spawn_scoped(s, || self.answer_here(cx, src, limit, commits, places))?;
            t.join().unwrap_or_else(|p| std::panic::resume_unwind(p))
        })
    }
    fn answer_here(&self, cx: &AnalysisContext, src: &str, limit: usize, commits: usize, places: bool) -> Result<Table> {
        let now = now();
        let w = Words { limits: cx.config.limits.clone(), ..words(&self.suppliers) };
        let q = read(src, &w, now)?;
        if q.at.is_some() && q.gone.is_some() { return Err(Error::invalid("`gone since` compares with the project as it is now, so it cannot stand with `at`")); }
        let known = { let (q, src) = (q.clone(), src.to_string()); move |w: &dyn World| -> Result<()> {
            let bad = named(&q, w)?;
            if bad.is_empty() { Ok(()) } else { Err(Error::invalid(format!("this query cannot be run\n\n{}", bad.iter().map(|p| p.show(&src)).collect::<Vec<_>>().join("\n\n")))) }
        } };
        let (a, b) = (q.clone(), q.clone());
        let since = q.new.clone().or(q.gone.clone());
        if let Some(rev) = &q.gone {
            let then = self.at(cx, None, None, commits, now, move |w| keys(&a, w))?;
            return self.at(cx, Some(rev), Some(Arc::new(Renames::since(cx, &version(&Setting::new(cx, commits, now, true)?, rev, false)?)?)), commits, now, move |w| { known(w)?; answer(&b, w, Some(&then), limit, places) }).map(|t| Table { since, ..t });
        }
        let then = match &q.new { Some(rev) => Some(self.at(cx, Some(rev), if q.at.is_none() { Some(Arc::new(Renames::since(cx, &version(&Setting::new(cx, commits, now, true)?, rev, false)?)?)) } else { None }, commits, now, move |w| keys(&a, w))?), None => None };
        self.at(cx, q.at.as_deref(), None, commits, now, move |w| { known(w)?; answer(&b, w, then.as_ref(), limit, places) }).map(|t| Table { since, ..t })
    }
}
/// Stack for one level of a query, more than a build without optimization takes.
const LEVEL: usize = 160 << 10;
impl Analysis for Ask {
    fn manifest(&self) -> Manifest {
        Manifest::new("ask", "Answers a question in Aperture's own query language (experimental); without a query, explains the language").group("search").words("query,language,data flow,call path,any question")
            .param("query", "such as: find functions f where f.complexity > 15 and not tests calls+ f", "").about().param("explain", "also list the steps taken", false)
            .param("commits", "how much history to know", 20_000u64).param("limit", "rows, if the query sets no limit", 100u64)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let src = cx.params.str("query");
        if src.trim().is_empty() { return Ok(Report::new("Query language", Shape::Table { columns: vec![], rows: vec![] }).note(page(&words(&self.suppliers)))); }
        let t = self.answer(cx, src, cx.params.usize("limit"), cx.params.usize("commits"), false)?;
        // What came and went was perhaps only moved. Git does not read dates
        // the way a query does.
        let since = t.since.filter(|r| cx.vcs.is_some_and(|v| v.position(r).is_ok()));
        // Say what is a guess, but only if something is.
        let unsure = t.sure.iter().filter(|s| **s != Sure::Yes).count();
        let (mut columns, mut rows) = (t.columns, t.rows);
        let ranges = rows.iter().flatten().any(|v| matches!(v, Value::Array(a) if a.len() == 2 && a.iter().all(Value::is_number)));
        for v in rows.iter_mut().flatten() { *v = match v.take() { Value::Array(a) if a.len() == 2 && a.iter().all(Value::is_number) => json!(format!("{} to {}", a[0], a[1])), Value::Array(a) => json!(a.iter().map(|x| x.as_str().map_or(x.to_string(), str::to_string)).collect::<Vec<_>>().join(", ")), v => v }; }
        if unsure > 0 { columns.push("certain".into()); for (r, s) in rows.iter_mut().zip(&t.sure) { r.push(json!(s.word())); } }
        let n = rows.len();
        let mut r = Report::new("Answer", Shape::Table { columns, rows });
        r.omitted = t.more as u64;
        if n == 0 { r = r.note("Nothing matches."); }
        if unsure > 0 { r = r.note(format!("{unsure} of these {n} rows rest on a link that could not be resolved for certain.")); }
        for n in t.notes { r = r.note(n); }
        if ranges { r = r.note("`2 to 5` means: certainly 2, possibly up to 5."); }
        if n > 0 && let Some(rev) = &since { r = r.next("changed-symbols", &[("from", rev)], "shows what was moved, renamed or edited"); }
        if cx.params.bool("explain") { for s in &t.steps { r = r.note(format!("{}{} → {}{} ({:.1} ms)", "  ".repeat(s.depth), s.label, s.yes, if s.may > s.yes { format!(" to {}", s.may) } else { String::new() }, s.time.as_secs_f64() * 1000.0)); } }
        Ok(r)
    }
}
