//! Risk scores, made of signals that are registered elsewhere.
//!
//! Projects differ too much for fixed limits, so a value counts by its rank
//! among the project's own files or commits. The score is the weighted mean
//! of those ranks.

pub mod changes;
mod custom;
pub mod files;
pub use custom::Custom;

use aperture_model::*;
use aperture_module_api::toml_value::Compose;
use aperture_module_api::*;
use serde_json::{Value, json};
use std::collections::BTreeSet;

struct Column { info: SignalInfo, weight: f64, values: Vec<f64> }

/// Share of `all` (sorted) below `x`, counting equals as half.
fn percentile(all: &[f64], x: f64) -> f64 {
    if all.is_empty() { return 0.5; }
    let (lo, hi) = (all.partition_point(|v| *v < x), all.partition_point(|v| *v <= x));
    (lo + hi) as f64 / 2.0 / all.len() as f64
}
/// The rank of each value among those that `judge` selects; NaN stays NaN.
fn ranks(values: &[f64], judge: std::ops::Range<usize>) -> Vec<f64> {
    let mut all: Vec<f64> = values[judge].iter().copied().filter(|v| !v.is_nan()).collect();
    all.sort_by(f64::total_cmp);
    values.iter().map(|v| if v.is_nan() { f64::NAN } else { percentile(&all, *v) }).collect()
}
/// Weighted mean of ranks, for each subject over the signals it has.
fn scores(columns: &[Column], n: usize, judge: std::ops::Range<usize>) -> Vec<f64> {
    let (mut sum, mut of) = (vec![0.0; n], vec![0.0; n]);
    for c in columns.iter().filter(|c| c.weight > 0.0) {
        for (i, r) in ranks(&c.values, judge.clone()).into_iter().enumerate() { if !r.is_nan() { sum[i] += r * c.weight; of[i] += c.weight; } }
    }
    sum.iter().zip(of).map(|(s, w)| if w > 0.0 { s / w } else { f64::NAN }).collect()
}
/// The signals to measure and how much each counts, then remarks on names the
/// project gives that no signal has.
fn weigh<'a, S: ?Sized>(all: &'a [std::sync::Arc<S>], info: impl Fn(&S) -> SignalInfo, c: Option<&Compose>) -> Result<(Vec<(&'a S, SignalInfo, f64)>, Vec<String>)> {
    let infos: Vec<SignalInfo> = all.iter().map(|s| info(s)).collect();
    let own = |id: &str| c.and_then(|c| c.weights.get(id)).copied();
    if let Some((k, _)) = c.iter().flat_map(|c| &c.weights).find(|w| !(w.1.is_finite() && *w.1 >= 0.0)) { return Err(Error::invalid(format!("the weight of `{k}` must be zero or more"))); }
    let offered = infos.iter().filter(|i| i.weight.is_some() || own(&i.id).is_some()).map(|i| i.id.clone());
    let mut chosen = choose(c, offered);
    // A weight is a wish to use it, also beside an explicit list.
    if let Some(c) = c { for k in c.weights.keys() { if !chosen.contains(k) && !c.off.contains(k) { chosen.push(k.clone()); } } }
    let mut missing = vec![];
    let v: Vec<_> = chosen.iter().filter_map(|id| match infos.iter().position(|i| i.id == *id) {
        Some(k) => Some((&*all[k], infos[k].clone(), own(id).or(infos[k].weight).unwrap_or(1.0))),
        None => { missing.push(format!("There is no signal `{id}`; `aperture analyze signals` lists them.")); None }
    }).collect();
    if !v.iter().any(|x| x.2 > 0.0) { return Err(Error::invalid("no signal has a weight above zero")); }
    Ok((v, missing))
}
/// A signal that fails, such as a plugin's, leaves the score to the others,
/// and the report says so.
fn take(columns: &mut Vec<Column>, missing: &mut Vec<String>, info: SignalInfo, weight: f64, subjects: usize, got: Result<Vec<f64>>) {
    match got {
        Ok(values) if values.len() == subjects => columns.push(Column { info, weight, values }),
        Ok(v) => missing.push(format!("The score does without `{}`: it gave {} values for {subjects} subjects.", info.id, v.len())),
        Err(e) => missing.push(format!("The score does without `{}`: {e}.", info.id)),
    }
}
fn number(v: f64) -> Value { if v.is_nan() { Value::Null } else if v.fract() == 0.0 && v.abs() < 1e15 { json!(v as i64) } else { json!((v * 100.0).round() / 100.0) } }
fn formula(columns: &[Column]) -> String { columns.iter().filter(|c| c.weight > 0.0).map(|c| if c.weight == 1.0 { c.info.id.clone() } else { format!("{} × {}", c.info.id, c.weight) }).collect::<Vec<_>>().join(", ") }

pub struct Risk;
impl Analysis for Risk {
    fn manifest(&self) -> Manifest {
        Manifest::new("risk", "Which files are most likely to have bugs, by signals such as how much they changed lately and how large they are?").group("bugs").words("defect prediction,bug prone,fragile files").history().param("commits", "how far back to look", 1000u64).param("path", "directory or glob", "")
            .param("tests", "include test files", false).param("limit", "rows", 30u64)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (g, ok, tests) = (cx.graph()?, cx.scope()?, cx.params.bool("tests"));
        let past = cx.past("HEAD", cx.params.usize("commits"))?;
        let files: Vec<FileSubject> = g.files().filter(|(_, n)| ok(n) && !n.lang().is_empty() && (tests || !cx.tests.file(n.path())) && past.files.contains_key(n.path())).map(|(_, n)| FileSubject { node: n, touches: past.touches(n.path()) }).collect();
        let (signals, mut missing) = weigh(cx.file_signals, |s| s.info(), cx.config.compose.get(cx.id))?;
        let mut columns = vec![];
        for (s, info, weight) in signals { take(&mut columns, &mut missing, info, weight, files.len(), s.measure(cx, &past, &files)); }
        if !columns.iter().any(|c| c.weight > 0.0) { return Err(Error::invalid(missing.join(" "))); }
        let score = scores(&columns, files.len(), 0..files.len());
        let items = files.iter().enumerate().filter(|(i, _)| !score[*i].is_nan()).map(|(i, f)| RankItem { label: f.node.path().to_string(), value: thousandths(score[i]), at: location(&f.node), extra: columns.iter().map(|c| (c.info.id.clone(), number(c.values[i]))).collect() });
        let top = files.iter().enumerate().filter(|(i, _)| !score[*i].is_nan()).max_by(|a, b| score[a.0].total_cmp(&score[b.0])).map(|(_, f)| f.node.path().to_string());
        let mut r = Report::ranking("Files by risk", "score", items, cx.params.usize("limit")).note("Where are bugs likely next? Files are ranked against each other, so do not compare scores between versions.").note(format!("score = mean rank among this project's changed files, 0 to 1, by: {}. Other columns are shown for context; `aperture analyze signals` explains them.", formula(&columns)))
            .note(format!("{} commits considered. A reason to look closer, not a verdict.", past.log.len()));
        r.notes.extend(missing);
        if let Some(p) = top { r = r.next("function-hotspots", &[("path", &p)], "shows which functions of the first file keep changing"); }
        Ok(if cx.vcs.is_some_and(|v| v.cut_off()) { r.note("This is a shallow clone: what happened before its oldest commit is not counted. `git fetch --unshallow` brings it.") } else { r })
    }
}

pub struct ChangeRisk;
impl Analysis for ChangeRisk {
    fn manifest(&self) -> Manifest {
        Manifest::new("change-risk", "How risky is this change compared with the project's earlier ones, and why? Or which past commits were the riskiest?").group("change").words("risky commit").of_change().param("commits", "history to compare with", 1000u64)
            .param("view", "change, or commits to rank the past ones", "change").param("limit", "rows", 30u64).part_of("review")
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let all = cx.candidates()?;
        let list = all.list();
        let mine = all.change.is_some().then(|| list.len() - 1);
        let past = mine.unwrap_or(list.len());
        // The oldest commits have no past to be judged by; they only teach.
        let judge = past / 2..past;
        let (signals, mut missing) = weigh(cx.change_signals, |s| s.info(), cx.config.compose.get(cx.id))?;
        let mut columns = vec![];
        for (s, info, weight) in signals { take(&mut columns, &mut missing, info, weight, list.len(), s.measure(cx, &list)); }
        if !columns.iter().any(|c| c.weight > 0.0) { return Err(Error::invalid(missing.join(" "))); }
        let score = scores(&columns, list.len(), judge.clone());
        let mut r = match cx.params.str("view") {
            "change" => {
                let Some(m) = mine else { return Ok(Report::new("Risk", Shape::Table { columns: vec![], rows: vec![] }).note("Nothing changed.")) };
                let enough = judge.len() >= 20;
                let rows = columns.iter().map(|c| {
                    let p = ranks(&c.values, judge.clone())[m];
                    vec![json!(c.info.id), number(c.values[m]), if enough && !p.is_nan() { json!(format!("{:.0}%", p * 100.0)) } else { Value::Null }, json!(c.info.about)]
                }).collect();
                let r = Report::new("Risk", Shape::Table { columns: ["signal", "this change", "commits with less", "what it is"].map(String::from).to_vec(), rows });
                let s = score[m];
                if !enough || s.is_nan() { r.note("Too little history to compare with.") } else { r.note(format!("On average higher than {:.0}% of the last {} commits: {}.", s * 100.0, judge.len(), if s >= 0.8 { "review with extra care" } else if s >= 0.5 { "above the usual" } else { "ordinary" })) }
            }
            "commits" => {
                let items = judge.clone().filter(|i| !score[*i].is_nan()).map(|i| {
                    let c = list[i].commit;
                    let mut extra: serde_json::Map<String, Value> = [("commit".to_string(), json!(list[i].id)), ("author".into(), json!(c.map(|c| &c.author)))].into_iter().collect();
                    extra.extend(columns.iter().map(|k| (k.info.id.clone(), number(k.values[i]))));
                    RankItem { label: c.map_or(String::new(), |c| c.summary.clone()), value: thousandths(score[i]), at: Location::default(), extra }
                });
                Report::ranking("Commits by risk", "score", items, cx.params.usize("limit")).note(format!("Each is judged by what was known before it, among the last {} commits, by: {}.", judge.len(), formula(&columns)))
            }
            v => return Err(Error::invalid(format!("view `{v}`; use change or commits"))),
        };
        r.notes.extend(missing);
        Ok(if cx.vcs.is_some_and(|v| v.cut_off()) { r.note("This is a shallow clone: what happened before its oldest commit is not counted. `git fetch --unshallow` brings it.") } else { r })
    }
}

pub struct Signals;
impl Analysis for Signals {
    fn manifest(&self) -> Manifest { Manifest::new("signals", "What are the risk scores made of, and what else could they use?").group("bugs").words("weights,what the score is made of") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let mut rows = vec![];
        let mut add = |report: &str, infos: Vec<SignalInfo>| {
            let c = cx.config.compose.get(report);
            let used: BTreeSet<String> = choose(c, infos.iter().filter(|i| i.weight.is_some()).map(|i| i.id.clone())).into_iter().chain(c.iter().flat_map(|c| c.weights.keys().filter(|k| !c.off.contains(k)).cloned())).collect();
            for i in infos {
                let w = c.and_then(|c| c.weights.get(&i.id)).copied().or(i.weight).unwrap_or(1.0);
                rows.push(vec![json!(report), json!(i.id), json!(if !used.contains(&i.id) { "off".to_string() } else if w == 0.0 { "shown".into() } else { w.to_string() }), json!(i.about)]);
            }
        };
        add("risk", cx.file_signals.iter().map(|s| s.info()).collect());
        add("change-risk", cx.change_signals.iter().map(|s| s.info()).collect());
        Ok(Report::new("Signals", Shape::Table { columns: ["used by", "signal", "weight", "what it is"].map(String::from).to_vec(), rows }).note("Set weights in aperture.toml, as in `[compose.risk]` with `weights = { authors = 1 }`. `[[signal]]` makes one from any analysis or plugin."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn col(weight: f64, values: &[f64]) -> Column { Column { info: SignalInfo::new("x", "", None), weight, values: values.to_vec() } }
    #[test]
    fn scores_are_weighted_ranks() {
        assert_eq!((percentile(&[1.0, 2.0, 2.0, 3.0], 2.0), percentile(&[1.0], 5.0), percentile(&[], 5.0)), (0.5, 1.0, 0.5));
        let c = [col(1.0, &[10.0, 20.0]), col(3.0, &[2.0, 1.0]), col(0.0, &[0.0, 9.0])];
        // Ranks 0.25 and 0.75, in opposite directions.
        assert_eq!(scores(&c, 2, 0..2), [(0.25 + 3.0 * 0.75) / 4.0, (0.75 + 3.0 * 0.25) / 4.0]);
        // Units do not matter, unknown values do not count, and those outside
        // the range are judged without judging.
        assert_eq!(scores(&[col(1.0, &[1e9, 2e9])], 2, 0..2), [0.25, 0.75]);
        assert_eq!(scores(&[col(1.0, &[1.0, f64::NAN]), col(1.0, &[2.0, 3.0])], 2, 0..2), [(0.5 + 0.25) / 2.0, 0.75]);
        assert_eq!(scores(&[col(1.0, &[1.0, 2.0, 9.0])], 3, 0..2)[2], 1.0);
        assert!(scores(&[col(1.0, &[f64::NAN])], 1, 0..1)[0].is_nan());
    }
}
