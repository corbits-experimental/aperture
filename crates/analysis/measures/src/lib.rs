//! Is this project better than before? Absolute numbers of two versions side
//! by side. What is measured comes from others.

use aperture_core::past;
use aperture_model::*;
use aperture_module_api::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// How many things a query of the project finds, as `[[measure]]` says.
pub struct Counted(toml_value::Measure, Better);
impl Counted {
    pub fn new(m: toml_value::Measure) -> Result<Self> {
        let better = match m.better.as_str() { "lower" => Better::Lower, "higher" => Better::Higher, "" => Better::Neither, b => return Err(Error::invalid(format!("[[measure]] {}: better = \"{b}\"; use lower or higher, or leave it out", m.id))) };
        if m.id.is_empty() || m.query.trim().is_empty() { return Err(Error::invalid(format!("[[measure]] {}: needs an `id` and a `query` whose rows are counted", m.id))); }
        Ok(Counted(m, better))
    }
}
impl ProjectMeasure for Counted {
    fn info(&self, _: &Limits) -> MeasureInfo { MeasureInfo::count(&self.0.id, if self.0.label.is_empty() { &self.0.id } else { &self.0.label }, self.1) }
    fn value(&self, cx: &AnalysisContext) -> Result<Option<f64>> {
        let r = (cx.run)("ask", json!({ "query": self.0.query, "limit": usize::MAX }))?;
        let Shape::Table { rows, .. } = r.shape else { return Err(Error::invalid(format!("[[measure]] {}: the query gives no rows", self.0.id))) };
        Ok(Some((rows.len() as u64 + r.omitted) as f64))
    }
}

type Values = Vec<(String, std::result::Result<Option<f64>, String>)>;
fn values(cx: &AnalysisContext) -> Result<Values> { Ok(cx.measures.iter().map(|m| (m.info(&cx.config.limits).id, m.value(cx).map_err(|e| e.to_string()))).collect()) }
fn shown(i: &MeasureInfo, v: f64) -> Value {
    // A sum of nothing is -0.
    let v = v + 0.0;
    if i.share { json!(format!("{:.1}%", v * 100.0)) } else if v.fract() == 0.0 { json!(v as i64) } else { json!((v * 10.0).round() / 10.0) }
}

pub struct Measures;
impl Analysis for Measures {
    fn manifest(&self) -> Manifest {
        let mut m = Manifest::new("measures", "Is the project better or worse than before, in numbers that can be compared between versions?").group("change").words("risk profile,maintainability,before and after,quality score,trend,refactoring").of_change().part_of("review");
        m.needs_history = false;
        m.details = "Unlike `risk`, which ranks the files of one version against each other, these are absolute. `[[measure]]` in aperture.toml adds your own: `id`, `label`, `better = \"lower\"` and a `query` whose rows are counted.".into();
        m
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let infos: Vec<MeasureInfo> = cx.measures.iter().map(|m| m.info(&cx.config.limits)).collect();
        let (mut notes, mut rows, mut same) = (vec![], vec![], vec![]);
        let text = |v: Vec<&str>| v.into_iter().map(String::from).collect::<Vec<_>>();
        if cx.vcs.is_none_or(|v| !matches!(v.head(), Ok(Some(_)))) {
            for (i, (_, v)) in infos.iter().zip(values(cx)?) {
                match v { Ok(Some(v)) => rows.push(vec![json!(i.label), shown(i, v)]), Ok(None) => notes.push(format!("Cannot be told here: {}.", i.label)), Err(e) => notes.push(format!("{}: {e}", i.label)) }
            }
            return Ok(Report { notes, ..Report::new("Measures", Shape::Table { columns: text(vec!["measure", "now"]), rows }) }.note("Without history there is nothing to compare with."));
        }
        let c = cx.change()?;
        let (old, now) = past::both(cx, values)?;
        let old: BTreeMap<String, _> = old.into_iter().collect();
        for (i, (id, now)) in infos.iter().zip(now) {
            match (old.get(&id), &now) {
                (Some(Ok(Some(a))), Ok(Some(b))) => {
                    let (x, y) = (shown(i, *a), shown(i, *b));
                    if x == y && cx.nested { same.push(i.label.clone()); continue; }
                    let word = if x == y { "" } else { match i.better { Better::Neither => "", Better::Lower => if b < a { "better" } else { "worse" }, Better::Higher => if b > a { "better" } else { "worse" } } };
                    rows.push(vec![json!(i.label), x, y, json!(word)]);
                }
                (Some(Err(e)), _) | (_, Err(e)) if !cx.nested => notes.push(format!("{}: {e}", i.label)),
                _ => if !cx.nested { notes.push(format!("Cannot be told for both versions: {}.", i.label)); },
            }
        }
        let mut r = Report::new("Before and after", Shape::Table { columns: text(vec!["measure", "before", "now", ""]), rows });
        r.notes = notes;
        if !cx.nested { r.notes.extend(past::leveled(cx)?.map(String::from)); }
        Ok(if cx.nested { r } else { r.note(format!("For {}.", c.title)) })
    }
}
