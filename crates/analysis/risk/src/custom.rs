//! Signals that a project makes of any analysis or plugin, with `[[signal]]`.

use aperture_model::*;
use aperture_module_api::toml_value::Signal;
use aperture_module_api::*;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

pub struct Custom(Signal);
impl Custom {
    pub fn new(s: Signal) -> Result<Self> {
        let bad = |what: &str| Err(Error::invalid(format!("[[signal]] {}: {what}", s.id)));
        if s.id.is_empty() { return bad("needs an id"); }
        if !matches!(s.of.as_str(), "file" | "change") { return bad("`of` is file or change"); }
        if !matches!(s.combine.as_str(), "" | "max" | "sum") { return bad("`combine` is max or sum"); }
        Ok(Custom(s))
    }
    pub fn of_files(&self) -> bool { self.0.of == "file" }
    fn about(&self) -> SignalInfo { SignalInfo::new(&self.0.id, if self.0.about.is_empty() { &self.0.analysis } else { &self.0.about }, Some(self.0.weight)) }
    fn combine(&self, a: f64, b: f64) -> f64 { if self.0.combine == "sum" { a + b } else { a.max(b) } }
    /// What the analysis ranks: by path, and by label where there is no path.
    fn values(&self, cx: &AnalysisContext, pass: &[&str]) -> Result<(HashMap<String, f64>, HashMap<String, f64>)> {
        let fail = |e: String| Error::invalid(format!("signal `{}`: {e}", self.0.id));
        let a = cx.analyses.iter().map(|a| a.manifest()).find(|m| m.id == self.0.analysis).ok_or_else(|| fail(format!("there is no analysis `{}`; if a plugin provides it, is this project trusted?", self.0.analysis)))?;
        let mut p: Map<String, Value> = pass.iter().filter(|k| a.params.iter().any(|x| x.name == **k)).filter_map(|k| Some((k.to_string(), cx.params.0.get(*k)?.clone()))).collect();
        if a.params.iter().any(|x| x.name == "limit") { p.insert("limit".into(), json!(10_000_000)); }
        p.extend(self.0.params.clone());
        let r = (cx.run)(&a.id, Value::Object(p))?;
        let Shape::Ranking { items, .. } = r.shape else { return Err(fail(format!("`{}` does not return a ranking", a.id))) };
        let (mut paths, mut labels): (HashMap<String, f64>, HashMap<String, f64>) = Default::default();
        for i in items {
            let (m, k) = if i.at.path.is_empty() { (&mut labels, i.label) } else { (&mut paths, i.at.path) };
            m.entry(k).and_modify(|v| *v = self.combine(*v, i.value)).or_insert(i.value);
        }
        Ok((paths, labels))
    }
}
impl FileSignal for Custom {
    fn info(&self) -> SignalInfo { self.about() }
    fn measure(&self, cx: &AnalysisContext, _: &Past, files: &[FileSubject]) -> Result<Vec<f64>> {
        let (paths, _) = self.values(cx, &["commits"])?;
        // Not ranked means nothing to report, which is the least.
        Ok(files.iter().map(|f| paths.get(f.node.path()).copied().unwrap_or(0.0)).collect())
    }
}
impl ChangeSignal for Custom {
    fn info(&self) -> SignalInfo { self.about() }
    /// Either the analysis ranks changes, by commit, or it ranks files: then a
    /// change counts by the files it touches, as they are today.
    fn measure(&self, cx: &AnalysisContext, changes: &[Candidate]) -> Result<Vec<f64>> {
        let (paths, labels) = self.values(cx, &["commits", "from", "to"])?;
        Ok(changes.iter().map(|c| labels.get(c.id).copied().or_else(|| c.files.iter().filter_map(|f| paths.get(&f.path).copied()).reduce(|a, b| self.combine(a, b))).unwrap_or(0.0)).collect())
    }
}
