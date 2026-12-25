//! Code found by example, for one question or as a project's own rules.

use aperture_model::*;
use aperture_module_api::*;
use aperture_syntax_kit::pattern::{self, Match, Pattern, Query};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Pattern, inside, not_inside, has, not_has; empty means absent.
type Texts<'a> = [&'a str; 5];

fn compile(cx: &AnalysisContext, path: &str, t: &Texts) -> Result<Query> {
    let one = |p: &str| if p.trim().is_empty() { Ok(None) } else { Pattern::compile(p, cx.files.frames(path), &|s| cx.files.parse(path, s)).map(Some) };
    Ok(Query { find: one(t[0])?, inside: one(t[1])?, not_inside: one(t[2])?, has: one(t[3])?, not_has: one(t[4])?, limits: cx.config.limits.clone() })
}
struct Hit { path: String, line: u32, end_line: u32, text: String, bindings: Vec<(String, String)> }

/// Matches in every file of the language that `ok` accepts, in reading order.
fn search(cx: &AnalysisContext, language: &str, t: &Texts, ok: &(dyn Fn(&str) -> bool + Sync)) -> Result<Vec<Hit>> {
    if language.is_empty() { return in_scope(cx, t, ok).map(|x| x.1); }
    let own = format!("x.{}", cx.files.extension(language)?);
    // Checks the pattern even when no file matches the scope.
    compile(cx, &own, t)?;
    let lang = cx.files.language(&own);
    let files: Vec<String> = cx.files.paths().into_iter().filter(|p| cx.files.language(p) == lang && ok(p)).collect();
    // One language may have several grammars, chosen by extension.
    let ext = |p: &str| p.rsplit_once('.').map_or("", |x| x.1).to_string();
    let mut by: BTreeMap<String, Query> = BTreeMap::new();
    for f in &files { let e = ext(f); if !by.contains_key(&e) && let Ok(q) = compile(cx, f, t) { by.insert(e, q); } }
    let mut out: Vec<Hit> = files.par_iter().flat_map_iter(|path| {
        let find = || {
            let q = by.get(&ext(path))?;
            let src = cx.files.source(path)?;
            if !q.words().all(|w| src.contains(w.as_str())) { return None; }
            let (kind, frames) = cx.files.opaque(path).unwrap_or(("", &[]));
            let inner = |body: &str| frames.iter().find_map(|(a, b)| { let s = format!("{a}{body}{b}"); let t = cx.files.parse(path, &s).filter(|t| !t.root_node().has_error())?; Some((s, t, a.len())) });
            let found: Vec<Match> = q.find(&src, &cx.files.parse(path, &src)?, kind, &inner);
            if found.is_empty() { return None; }
            let starts = line_starts(&src);
            let line = |at: u32| starts.partition_point(|s| *s <= at) as u32;
            let get = |s: Span| src.get(s.start as usize..s.end as usize).unwrap_or("").to_string();
            Some(found.into_iter().map(|m| Hit { path: path.clone(), line: line(m.span.start), end_line: line(m.span.end.max(m.span.start + 1) - 1), text: get(m.span), bindings: m.bindings.into_iter().map(|(n, s)| (n, get(s))).collect() }).collect::<Vec<_>>())
        };
        find().unwrap_or_default()
    }).collect();
    out.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    Ok(out)
}
/// The languages of the files that `ok` accepts, the most common first.
fn spoken(cx: &AnalysisContext, ok: &(dyn Fn(&str) -> bool + Sync)) -> Vec<&'static str> {
    let mut n: BTreeMap<&str, usize> = BTreeMap::new();
    for p in cx.files.paths().iter().filter(|p| ok(p)) { if let Some(l) = cx.files.language(p) { *n.entry(l).or_default() += 1; } }
    let mut v: Vec<_> = n.into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    v.into_iter().map(|x| x.0).collect()
}
/// Matches in every language of the scope in which this is code, and those
/// languages.
fn in_scope(cx: &AnalysisContext, t: &Texts, ok: &(dyn Fn(&str) -> bool + Sync)) -> Result<(Vec<&'static str>, Vec<Hit>)> {
    let (mut read, mut hits, mut why) = (vec![], vec![], None);
    for l in spoken(cx, ok) {
        // A language without a name of its own to ask for has no patterns.
        if cx.files.extension(l).is_err() { continue; }
        match search(cx, l, t, ok) { Ok(h) => { read.push(l); hits.extend(h); } Err(e) => why = why.or(Some(e)) }
    }
    if read.is_empty() { return Err(why.unwrap_or_else(|| Error::not_found("code in this place"))); }
    hits.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    Ok((read, hits))
}
/// Why nothing was found, for whoever wonders if the pattern was understood.
fn nothing(cx: &AnalysisContext, language: &str, p: &str, ok: &dyn Fn(&str) -> bool) -> Result<String> {
    let own = format!("x.{}", cx.files.extension(language)?);
    let (q, lang) = (compile(cx, &own, &[p, "", "", "", ""])?, cx.files.language(&own));
    let p = q.find.as_ref().expect("a pattern");
    let rare = p.words.iter().max_by_key(|w| w.len());
    let (mut files, mut example) = (0, None);
    for f in cx.files.paths().into_iter().filter(|f| cx.files.language(f) == lang && ok(f)) {
        let Some(src) = cx.files.source(&f).filter(|s| p.words.iter().all(|w| s.contains(w.as_str()))) else { continue };
        files += 1;
        if example.is_none() && let Some(at) = rare.and_then(|w| src.find(w.as_str())) { example = Some(format!("{f}:{}", src.as_bytes()[..at].iter().filter(|b| **b == b'\n').count() + 1)); }
    }
    Ok(pattern::nothing(p, files, example.as_deref()))
}
fn short(s: &str, n: usize) -> String { if s.chars().count() <= n { s.into() } else { s.chars().take(n).collect::<String>() + "…" } }

pub struct Find;
impl Analysis for Find {
    fn manifest(&self) -> Manifest {
        Manifest::new("pattern", "Where is code like this example? $X is any one part, $$$X any number of parts, and a repeated name must repeat the code.")
            .param("pattern", "a complete expression, statement or definition, such as `$X.unwrap()`", "").about().param("language", "typescript, tsx, javascript, rust, python or go; empty for every language of the project in which it is code", "")
            .param("inside", "only within code like this", "").param("not_inside", "not within code like this", "").param("has", "only if it contains code like this", "").param("not_has", "only if it contains no code like this", "")
            .param("path", "directory or glob", "").param("limit", "rows", 100u64)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let p = |k| cx.params.str(k);
        if p("pattern").trim().is_empty() { return Err(Error::invalid("give a `pattern`")); }
        let ok = cx.within(p("path"))?;
        let t = [p("pattern"), p("inside"), p("not_inside"), p("has"), p("not_has")];
        let (read, hits) = if p("language").is_empty() { in_scope(cx, &t, &ok)? } else { (vec![], search(cx, p("language"), &t, &ok)?) };
        let limit = cx.params.usize("limit");
        let rows: Vec<Vec<Value>> = hits.iter().take(limit).map(|h| vec![json!(h.path), json!(h.line), json!(h.end_line), json!(short(&h.text, 400)), Value::Object(h.bindings.iter().map(|(k, v)| (k.clone(), json!(short(v, 200)))).collect())]).collect();
        let mut r = Report::new("Code like the pattern", Shape::Table { columns: ["path", "line", "end_line", "code", "parts"].map(String::from).to_vec(), rows });
        if hits.is_empty() { r = r.note(nothing(cx, read.first().copied().unwrap_or(p("language")), p("pattern"), &ok)?); }
        if !read.is_empty() { r = r.note(format!("Read as {}.", read.join(", "))); }
        r.omitted = hits.len().saturating_sub(limit) as u64;
        Ok(r)
    }
}

/// The rules of a project, however each is written: one part for each way.
pub struct Rules;
impl Analysis for Rules {
    fn applies(&self, c: &toml_value::Config) -> bool { !c.rules.is_empty() }
    fn manifest(&self) -> Manifest {
        rule_params(Manifest::new("rules", "Where does code break this project's own rules, the [[rule]] entries in aperture.toml?")).part_of("problems")
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let only = cx.params.str("rule");
        if !cx.config.rules.iter().any(|r| only.is_empty() || r.id == only) { return Err(Error::invalid(if only.is_empty() { "aperture.toml has no [[rule]]; each needs an id, a message, and a pattern with its language or a query".to_string() } else { format!("no rule `{only}` in aperture.toml") })); }
        for r in &cx.config.rules { r.check()?; }
        let (items, notes) = cx.merged(&[("limit", 100_000.into())], &|_, _| true);
        let mut r = Report::findings("Project rules", items, cx.params.usize("limit"));
        r.notes = notes;
        Ok(r)
    }
}

pub struct PatternRules;
impl Analysis for PatternRules {
    fn applies(&self, c: &toml_value::Config) -> bool { c.rules.iter().any(|r| r.query.is_empty()) }
    fn manifest(&self) -> Manifest {
        rule_params(Manifest::new("pattern-rules", "Where does code match the `pattern` of a [[rule]] in aperture.toml?")).part_of("rules")
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let mut items = vec![];
        for (r, here) in cx.rules(|r| r.query.is_empty())? {
            let err = |e: Error| Error::invalid(format!("rule {}: {e}", r.id));
            let severity = r.check()?;
            let mut seen: BTreeMap<u64, u32> = BTreeMap::new();
            for h in search(cx, &r.language, &[&r.pattern, &r.inside, &r.not_inside, &r.has, &r.not_has], &here).map_err(err)? {
                let mut message = r.message.clone();
                // Longer names first, so that $AB is not read as $A.
                let mut b = h.bindings.clone();
                b.sort_by_key(|x| std::cmp::Reverse(x.0.len()));
                for (k, v) in &b { message = message.replace(&format!("${k}"), &short(&v.split_whitespace().collect::<Vec<_>>().join(" "), 80)); }
                // The same code in the same file is told apart by its order.
                let id = stable_hash_parts(&[&r.id, &h.path, &h.text.split_whitespace().collect::<Vec<_>>().join(" ")]);
                let nth = seen.entry(id).and_modify(|n| *n += 1).or_insert(0);
                items.push(Finding::new(&r.id, severity, Location::of(h.path, h.line), message, format!("{:016x}", id.wrapping_add(*nth as u64))));
            }
        }
        Ok(Report::findings("Rules by pattern", items, cx.params.usize("limit")))
    }
}
