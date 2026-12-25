//! Parameters that could be taken away, since every call gives them the same.
//!
//! Who calls a function comes from [`aperture_core::callers`], what a call
//! gives from [`aperture_flow::Written`]. Here the two are only put together,
//! and only functions are judged whose callers are all known.

use aperture_core::Abilities;
use aperture_core::callers::{Site, Why};
use aperture_flow::{Const, For, Given, Position, Takes, Written, matched};
use aperture_model::*;
use aperture_module_api::*;
use rayon::prelude::*;
use std::collections::BTreeMap;

pub struct ConstantParameters;
impl Analysis for ConstantParameters {
    fn manifest(&self) -> Manifest {
        let mut m = Manifest::new("constant-parameters", "Which parameters get the same value from every caller, so that they could go?")
            .group("quality").words("always the same argument,unnecessary parameter,signature,simplify,actual value")
            .param("calls", "least number of calls", 2u64).param("exported", "also judge what a package offers, or may offer, to other projects, by the calls in this one", false)
            .param("path", "directory or glob", "").param("limit", "rows", 100u64);
        m.details = "A function is judged only if all its callers are known; the note says how many were not, and why. The same value is the same literal, constant or function; a call that leaves a parameter out gives its default. Functions of tests are left out, but calls from tests count.".into();
        m
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (g, ok, callers) = (cx.graph()?, cx.scope()?, cx.callers()?);
        let least = cx.params.usize("calls").max(1);
        let mut open: BTreeMap<Why, usize> = BTreeMap::new();
        let mut asked: Vec<(usize, Vec<Site>)> = vec![];
        for (i, n) in g.symbols() {
            if !aperture_core::around::callable(&n) || !ok(&n) || cx.tests.symbol(&n) || n.sub() == SymbolKind::Macro.as_str() { continue; }
            match callers.of(cx.files, i, cx.params.bool("exported")) {
                Ok(sites) => if sites.len() >= least { asked.push((i, sites)); },
                Err(why) => *open.entry(why).or_default() += 1,
            }
        }
        // Every file is read once, for what it calls and for what it defines.
        let mut by_file: BTreeMap<&str, (Vec<usize>, Vec<(usize, usize)>)> = BTreeMap::new();
        for (k, (i, sites)) in asked.iter().enumerate() {
            by_file.entry(g.at(*i).path()).or_default().0.push(k);
            for (s, x) in sites.iter().enumerate() { by_file.entry(&x.path).or_default().1.push((k, s)); }
        }
        let files: Vec<_> = by_file.into_iter().collect();
        let step = cx.progress.step("read calls, by file", files.len());
        type Read = (Vec<(usize, Option<Vec<Takes>>)>, Vec<((usize, usize), Option<Vec<Given>>)>);
        let read: Vec<Read> = files.par_iter().filter(|_| step.next()).map(|(path, (defs, sites))| {
            let src = cx.files.source(path).unwrap_or_default();
            let w = Written::new(cx.files, path, &src);
            (defs.iter().map(|k| (*k, w.as_ref().and_then(|w| w.takes(name_of(cx.files, &g.at(asked[*k].0))?)))).collect(),
             sites.iter().map(|x| (*x, w.as_ref().and_then(|w| w.gives(asked[x.0].1[x.1].at)))).collect())
        }).collect();
        drop(step);
        cx.progress.check()?;
        let mut takes: Vec<Option<Vec<Takes>>> = vec![None; asked.len()];
        let mut gives: Vec<Vec<Option<Vec<Given>>>> = asked.iter().map(|x| vec![None; x.1.len()]).collect();
        for (d, s) in read { for (k, t) in d { takes[k] = t; } for ((k, s), v) in s { gives[k][s] = v; } }
        let (mut items, mut unread, mut judged) = (vec![], 0, 0);
        for (((i, sites), takes), gives) in asked.iter().zip(&takes).zip(&gives) {
            let (Some(takes), Some(gives)) = (takes, gives.iter().map(Option::as_deref).collect::<Option<Vec<_>>>()) else { unread += 1; continue };
            judged += 1;
            items.extend(constant(&g, *i, sites, takes, &gives, least));
        }
        let mut r = Report::findings("Parameters that are always the same", items, cx.params.usize("limit")).note(format!("{judged} functions judged, whose callers are all known."));
        if unread > 0 { r = r.note(format!("Not judged: {unread} with a call, or a signature, that cannot be read.")); }
        let mut left: Vec<(Why, usize)> = open.into_iter().filter(|x| x.1 > 0).collect();
        left.sort_by_key(|x| std::cmp::Reverse(x.1));
        if !left.is_empty() { r = r.note(format!("Not judged, since others may call them: {}.", left.iter().map(|(w, n)| format!("{n} {}", w.says())).collect::<Vec<_>>().join(", "))); }
        if left.iter().any(|x| matches!(x.0, Why::Public | Why::MaybePublic)) { r = r.note("`exported=true` judges exported ones by the calls in this project."); }
        Ok(r)
    }
}
/// Where the name of a function is written.
fn name_of(files: &dyn FactsView, n: &Node) -> Option<u32> {
    files.facts(n.path())?.defs.iter().find(|d| d.span.start == n.start && d.span.end == n.end && d.name == n.name()).map(|d| d.name_span.start)
}
fn constant(g: &CodeGraph, i: usize, sites: &[Site], takes: &[Takes], gives: &[&[Given]], least: usize) -> Vec<Finding> {
    let n = g.at(i);
    let class = g.inc(i).find(|(e, j)| e.kind == EdgeKind::Contains && aperture_core::around::is_type(&g.at(*j))).map(|(_, j)| g.at(j).name());
    // `T::f(x, …)`, and in Python `T.f(x, …)`, give the object themselves.
    let explicit = |v: &[Given]| match v.iter().find(|x| x.position == Position::Receiver) { None => n.sub() == SymbolKind::Method.as_str(), Some(o) => class == Some(&o.text) && takes.first().is_some_and(|t| t.name == "self") };
    let given: Vec<Vec<For>> = gives.iter().map(|v| matched(takes, v, explicit(v))).collect();
    let mut out = vec![];
    for (p, t) in takes.iter().enumerate() {
        if t.name.is_empty() || t.name.starts_with('_') || !matches!(t.position, Position::At(_) | Position::Named(_)) { continue; }
        let own = |s: &Site, v: &Given| s.from == i && v.text == t.name;
        // A function that calls itself hands its own on.
        let there: Vec<(&Site, &For)> = sites.iter().zip(&given).map(|(s, v)| (s, &v[p])).filter(|(s, v)| !matches!(v, For::Value(x) if own(s, x))).collect();
        if there.len() < least { continue; }
        let default = t.default.as_deref().map(|d| (key(g, n.path(), d, None), d));
        let says = |s: &Site, v: &For| match v {
            For::Value(x) => key(g, &s.path, &x.text, Some(x.at)).map(|k| (k, x.text.clone())),
            For::Nothing => default.as_ref().map_or(Some(("undefined".into(), "left out".into())), |(k, d)| Some((k.clone().unwrap_or_else(|| format!("default {d}")), d.to_string()))),
            For::Unknown => None,
        };
        let Some(first) = says(there[0].0, there[0].1) else { continue };
        if !there[1..].iter().all(|(s, v)| says(s, v).is_some_and(|x| x.0 == first.0)) { continue; }
        let none = there.iter().all(|x| *x.1 == For::Nothing);
        let what = match (none, t.default.as_deref()) {
            (true, Some(d)) => format!("nobody gives `{}`, so it is always its default `{}`", t.name, short(d)),
            (true, None) => format!("nobody gives `{}`", t.name),
            _ => format!("`{}` is always `{}`", t.name, short(&first.1)),
        };
        out.push(Finding::new("constant-parameter", Severity::Note, Location { id: Some(n.id), path: n.path().to_string(), line: n.line }, format!("{} {what} ({} call{})", n.qname(), there.len(), if there.len() == 1 { "" } else { "s" }), format!("{}:{}", n.id, t.name)));
    }
    out
}
fn short(s: &str) -> String { if s.chars().count() > 40 { format!("{}…", s.chars().take(39).collect::<String>()) } else { s.into() } }
/// What tells one value from another: a literal, or the constant or function
/// that a name leads to. `None` for anything that may change.
fn key(g: &CodeGraph, path: &str, text: &str, at: Option<u32>) -> Option<String> {
    match Const::read(text) {
        Some(Const::None) => return Some(text.into()),
        Some(c @ (Const::Text(_) | Const::Number(_) | Const::Bool(_))) => return Some(format!("{c:?}")),
        _ => {}
    }
    let at = at?;
    if text.is_empty() || !text.chars().all(|c| c.is_alphanumeric() || "_$.:".contains(c)) { return None; }
    let last = at + text.rfind(['.', ':']).map_or(0, |i| i + 1) as u32;
    let to = g.written_in(path).filter(|e| e.start == last && e.best() && e.kind.is_use()).map(|e| e.to).min_by_key(|t| g.at(*t).id)?;
    let to_kind = SymbolKind::parse(g.at(to).sub())?;
    matches!(to_kind, SymbolKind::Constant | SymbolKind::EnumMember | SymbolKind::Function).then(|| format!("symbol {to}"))
}
