//! Where change happens, together with what, and by whom.

mod deep;
mod pairs;
use pairs::co_changes;
mod left_out;
pub use deep::{BugOrigins, FunctionHotspots};
pub use left_out::LeftOut;

use aperture_core::Abilities;
use aperture_model::*;
use aperture_module_api::*;
use std::collections::{BTreeMap, BTreeSet};

fn past(cx: &AnalysisContext) -> Result<std::sync::Arc<Past>> { cx.past("HEAD", cx.params.usize("commits")) }
fn base(id: &str, q: &str) -> Manifest { Manifest::new(id, q).history().param("commits", "how far back to look", 1000u64).param("path", "directory or glob", "") }

pub struct Hotspots;
impl Analysis for Hotspots {
    fn manifest(&self) -> Manifest { base("hotspots", "Which complicated files change most often?").group("bugs").words("churn,changes most,Tornhill").param("view", "ranking or treemap", "ranking").param("limit", "rows", 30u64) }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (g, ok) = (cx.graph()?, cx.scope()?);
        let past = past(cx)?;
        let (log, ch) = (&past.log, &past.files);
        let mut cplx: BTreeMap<&str, f64> = BTreeMap::new();
        for (_, n) in g.symbols() { if let Some(c) = metric(&n, "complexity") { *cplx.entry(n.path()).or_default() += c; } }
        let rows: Vec<(Node<'_>, f64, f64)> = g.files().filter(|(_, n)| ok(n) && !n.lang().is_empty()).map(|(_, n)| (n, ch.get(n.path()).map_or(0.0, |v| v.len() as f64), cplx.get(n.path()).copied().unwrap_or(0.0))).collect();
        let score = |c: f64, x: f64| (c * (1.0 + x).ln() * 10.0).round() / 10.0;
        let r = match cx.params.str("view") {
            "ranking" => Report::ranking("Hotspots", "score", rows.iter().filter(|r| r.1 > 0.0).map(|(n, c, x)| rank(n, score(*c, *x), [("changes", (*c).into()), ("complexity", (*x).into())])), cx.params.usize("limit")).note("score = changes × ln(1 + total complexity)"),
            "treemap" => Report::new("Code size, colored by number of changes", Shape::Tree { root: path_tree(rows.iter().map(|(n, c, _)| (n.path().to_string(), String::new(), n.end_line as f64, *c, location(n))).collect()) }),
            v => return Err(Error::invalid(format!("view `{v}`; use ranking or treemap"))),
        };
        Ok(r.note(format!("{} commits considered.", log.len())))
    }
}

type Pair<'a> = (&'a str, &'a str);
type CoChanges<'a> = Vec<(Pair<'a>, u32, f64, usize)>;
type HistoryInputs<'a> = (Vec<Vec<&'a str>>, BTreeSet<Pair<'a>>);
fn inputs<'a>(cx: &AnalysisContext, g: &'a CodeGraph, past: &'a Past) -> Result<HistoryInputs<'a>> {
    let ok = cx.scope()?;
    let (log, ch) = (&past.log, &past.files);
    let live: BTreeMap<&str, Node<'_>> = g.files().filter(|(_, n)| ok(n)).map(|(_, n)| (n.path(), n)).collect();
    let max = cx.params.usize("max_files");
    let mut per: Vec<Vec<&str>> = vec![vec![]; log.len()];
    for (p, v) in ch { if live.contains_key(p.as_str()) { for i in v { if log[*i].changes.len() <= max { per[*i].push(p); } } } }
    let ties = cx.ties()?;
    let linked: BTreeSet<(&str, &str)> = ties.iter().map(|t| { let (a, b) = (g.at(t.from as usize).path(), g.at(t.to as usize).path()); (a.min(b), a.max(b)) }).collect();
    for paths in &mut per {paths.sort_unstable(); paths.dedup();}
    Ok((per,linked))
}
pub struct CoChange;
impl Analysis for CoChange {
    fn describe_scope(&self,_:&str)->bool {true}
    fn manifest(&self) -> Manifest {
        let mut schema = PredicateSchema::new("history.co_change", "cochanges", &["file", "file"], None);
        schema.version = 2;
        schema.endpoints = vec!["file".into(), "partner".into()];
        schema.symmetric = true;
        schema.fields = [("together".into(), Scalar::Integer), ("likely_share".into(), Scalar::Number), ("linked".into(), Scalar::Boolean)].into();
        base("co-change", "Which files change together, especially without importing each other?").predicate(schema).group("bugs").words("logical coupling,change coupling,hidden dependency").param("min_together", "ignore rarer pairs", 3u64)
            .param("max_files", "ignore commits touching more files than this", 30u64).param("hidden", "only pairs without an import or resolved use between them", false).param("view", "ranking, matrix or pairs (limit counts unordered pairs)", "ranking").param("limit", "rows", 30u64)
    }
    fn produce(&self, cx: &AnalysisContext, schema: &PredicateSchema) -> Result<PredicateBatch> {
        let g = cx.graph()?;
        let past = past(cx)?;
        let input = inputs(cx,&g,&past)?;
        let commits: Vec<_> = past.log.iter().map(|c| &c.commit.id).collect();
        // Churn maps historical names to current paths. The resolved ties
        // and live file set can change even when HEAD stays fixed.
        cx.cached_batch(schema, &(1u32, commits, &input), || {
            let linked=&input.1;
            let rows=co_changes(cx,&input)?;
            let scope = format!("{} commits, max_files={}, min_together={}, hidden={}, path={:?}, excluding generated files", past.log.len(), cx.params.usize("max_files"), cx.params.usize("min_together"), cx.params.bool("hidden"), cx.params.str("path"));
            let rows = rows.into_iter().map(|((a,b), n, share, commit)| {
                let mut row = Assertion::new(vec![a.into(),b.into()], ());
                row.evidence.insert(past.log[commit].commit.id.clone());
                row.fields = [("together".into(), n.into()), ("likely_share".into(), share.into()), ("linked".into(), linked.contains(&(a,b)).into())].into();
                row
            }).collect();
            Ok(PredicateBatch::complete(scope, rows))
        })
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let g = cx.graph()?;
        let past = past(cx)?;
        let input=inputs(cx,&g,&past)?;
        let linked=&input.1;
        let rows=co_changes(cx,&input)?;
        if cx.params.str("view") == "pairs" {
            let limit = cx.params.usize("limit");
            let omitted = rows.len().saturating_sub(limit);
            let rows = rows.into_iter().take(limit).flat_map(|((a, b), n, _, _)| {
                [vec![a.into(), b.into(), n.into()], vec![b.into(), a.into(), n.into()]]
            }).collect();
            let mut report = Report::new("Files changed together", Shape::Table {
                columns: vec!["file".into(), "partner".into(), "together".into()], rows,
            });
            report.omitted = 2 * omitted as u64;
            return Ok(report);
        }
        if cx.params.str("view") == "matrix" {
            let mut w: BTreeMap<&str, u32> = BTreeMap::new();
            for ((a, b), n, _, _) in &rows { *w.entry(a).or_default() += n; *w.entry(b).or_default() += n; }
            let mut names: Vec<&str> = w.keys().copied().collect();
            names.sort_by_key(|n| (std::cmp::Reverse(w[n]), *n));
            let omitted = names.len().saturating_sub(cx.params.usize("limit")) as u64;
            names.truncate(cx.params.usize("limit"));
            names.sort_unstable();
            let m: BTreeMap<(&str, &str), f64> = rows.iter().map(|(k, n, _, _)| (*k, *n as f64)).collect();
            let values = names.iter().map(|a| names.iter().map(|b| m.get(&(*a.min(b), *a.max(b))).copied().unwrap_or(0.0)).collect()).collect();
            let n: Vec<String> = names.iter().map(|s| s.to_string()).collect();
            let mut r = Report::new("Files changed together", Shape::Matrix { rows: n.clone(), columns: n, values });
            r.omitted = omitted;
            return Ok(r);
        }
        let live: BTreeMap<_,_> = g.files().map(|(_, n)| (n.path(), n)).collect();
        let items = rows.into_iter().map(|((a, b), n, j, _)| RankItem { label: format!("{a} ↔ {b}"), value: thousandths(j), at: location(&live[a]), extra: [("together".to_string(), n.into()), ("with".into(), b.into()), ("import_between".into(), linked.contains(&(a, b)).into())].into_iter().collect() });
        Ok(Report::ranking("Files changed together", "likely share", items, cx.params.usize("limit")).note("likely share = share of commits touching either file that touched both, lowered when there are few commits (95% Wilson bound)"))
    }
}

pub struct Ownership;
impl Analysis for Ownership {
    fn manifest(&self) -> Manifest { base("ownership", "Who changes each module, and where does one person hold all the knowledge?").group("bugs").words("bus factor,authors,knowledge,who wrote").param("depth", "directory depth to group by", 2u64).param("limit", "rows", 40u64) }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let ok = cx.scope()?;
        let past = past(cx)?;
        let log = &past.log;
        let g = cx.graph()?;
        let live: BTreeSet<&str> = g.files().filter(|(_, n)| ok(n)).map(|(_, n)| n.path()).collect();
        let d = cx.params.usize("depth").max(1);
        let mut by: BTreeMap<String, BTreeMap<&str, BTreeSet<usize>>> = BTreeMap::new();
        for (p, v) in &past.files {
            if !live.contains(p.as_str()) { continue; }
            let s: Vec<&str> = p.split('/').collect();
            let m = if s.len() == 1 { ".".to_string() } else { s[..(s.len() - 1).min(d)].join("/") };
            for i in v.iter().copied() { by.entry(m.clone()).or_default().entry(&log[i].commit.author).or_default().insert(i); }
        }
        let mut rows: Vec<(usize, Vec<serde_json::Value>)> = by.into_iter().map(|(m, a)| {
            let total: usize = a.values().map(|c| c.len()).sum();
            let mut v: Vec<(&str, usize)> = a.iter().map(|(n, c)| (*n, c.len())).collect();
            v.sort_by(|x, y| y.1.cmp(&x.1).then(x.0.cmp(y.0)));
            let (mut sum, mut bus) = (0, 0);
            for (_, c) in &v { sum += c; bus += 1; if sum * 2 > total { break; } }
            (total, vec![m.into(), total.into(), v.len().into(), v[0].0.into(), ((v[0].1 as f64 / total as f64 * 100.0).round() / 100.0).into(), bus.into()])
        }).collect();
        rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1[0].as_str().cmp(&b.1[0].as_str())));
        let omitted = rows.len().saturating_sub(cx.params.usize("limit")) as u64;
        rows.truncate(cx.params.usize("limit"));
        let mut r = Report::new("Ownership", Shape::Table { columns: ["module", "commits", "authors", "main author", "share", "bus factor"].map(String::from).to_vec(), rows: rows.into_iter().map(|r| r.1).collect() }).note("bus factor = fewest authors who made more than half of the commits");
        r.omitted = omitted;
        Ok(r)
    }
}

/// Reads stored series, so it needs a backfill first.
pub struct Trend;
impl Analysis for Trend {
    fn manifest(&self) -> Manifest {
        Manifest::new("trend", "How did size or complexity change over history? Run a history backfill first.").group("bugs").words("over time,growth").history()
            .param("metric", "repo.lines, repo.files, repo.symbols, repo.complexity, file.lines, file.complexity, file.changes or symbol.complexity", "repo.complexity")
            .param("series", "file path, or path#symbol; empty for repo metrics or the largest movers", "").param("limit", "lines", 8u64)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let m = cx.metrics.ok_or_else(|| Error::Unsupported("no metric store is configured".into()))?;
        let (name, s) = (cx.params.str("metric"), cx.params.str("series"));
        let mut lines = if !s.is_empty() || name.starts_with("repo.") { vec![SeriesLine { name: if s.is_empty() { name.into() } else { s.into() }, points: m.series(name, s)? }] } else {
            let mut v: Vec<SeriesLine> = m.scan(name, i64::MIN, i64::MAX)?.into_iter().map(|(name, points)| SeriesLine { name, points }).collect();
            let moved = |l: &SeriesLine| l.points.first().zip(l.points.last()).map_or(0.0, |(a, b)| (b.1 - a.1).abs());
            v.sort_by(|a, b| moved(b).total_cmp(&moved(a)).then_with(|| a.name.cmp(&b.name)));
            v
        };
        lines.retain(|l| !l.points.is_empty());
        if lines.is_empty() { return Err(Error::not_found(format!("points for {name} {s}; run the history backfill first"))); }
        let omitted = lines.len().saturating_sub(cx.params.usize("limit")) as u64;
        lines.truncate(cx.params.usize("limit"));
        let mut r = Report::new(format!("{name} over history"), Shape::Series { metric: name.into(), lines }).note("Time is the commit's position in first-parent history. A file or symbol has a point only where it changed.");
        r.omitted = omitted;
        Ok(r)
    }
}

/// Lower end of the 95% Wilson interval, so 3 of 3 does not outrank 40 of 45.
fn likely_share(k: u32, n: u32) -> f64 {
    let (k, n, z) = (k as f64, n as f64, 1.96f64);
    let p = k / n;
    ((p + z * z / (2.0 * n) - z * (p * (1.0 - p) / n + z * z / (4.0 * n * n)).sqrt()) / (1.0 + z * z / n)).max(0.0)
}
