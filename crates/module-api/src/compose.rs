//! Putting reports together from parts that do not know each other.
//!
//! An analysis says which reports it belongs to with [`Manifest::part_of`].
//! The report asks for its parts and never names them, so adding a check, a
//! smell or a section means registering one module. `[compose.<report>]` in
//! `aperture.toml` chooses among them.

use crate::toml_value::Compose;
use crate::*;
use std::any::Any;
use std::collections::HashMap;
use std::sync::Mutex;

/// What analyses that run for one request share, so that splitting a report
/// into parts does not repeat work.
#[derive(Default)]
pub struct Memo(Mutex<HashMap<String, Arc<dyn Any + Send + Sync>>>);
impl Memo {
    /// `key` must name everything the value depends on.
    pub fn get<T: Any + Send + Sync>(&self, key: &str, make: impl FnOnce() -> Result<T>) -> Result<Arc<T>> {
        let hit = self.0.lock().unwrap().get(key).cloned();
        if let Some(x) = hit && let Ok(x) = x.downcast::<T>() { return Ok(x); }
        // Not under the lock: making one value may need another.
        let x = Arc::new(make()?);
        self.0.lock().unwrap().insert(key.into(), x.clone());
        Ok(x)
    }
}

/// What outlives a request, in a process that stays.
#[derive(Default)]
pub struct Kept { /// Until anything in the index changes.
    pub index: Arc<Memo>, /// As long as the process.
    pub content: Arc<Memo> }

/// How one part of a report went.
pub struct Part { pub id: String, pub manifest: Option<Manifest>, pub result: Result<Report> }
impl Part {
    /// A part that could not run is a finding, so that a check which fails to
    /// start never looks like one that passed.
    pub fn failure(&self) -> Option<Finding> {
        let e = self.result.as_ref().err()?;
        Some(failed(&self.id, format!("`{}` could not run: {e}", self.id)))
    }
}

/// The rule of findings about a check itself, which have no place in the code.
pub const FAILED: &str = "part-failed";
fn failed(id: &str, message: String) -> Finding { Finding::new(FAILED, Severity::Error, Location::default(), message, format!("{FAILED}:{id}")) }

/// Which of `all` to use: those that offer themselves, in the order they were
/// registered, unless the project says otherwise. Names may be unknown.
pub fn choose(c: Option<&Compose>, offered: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut v: Vec<String> = match c.and_then(|c| c.parts.clone()) { Some(p) => p, None => offered.into_iter().collect() };
    if let Some(c) = c {
        for a in &c.add { if !v.contains(a) { v.push(a.clone()); } }
        v.retain(|x| !c.off.contains(x));
    }
    v
}

/// Parameters of every analysis that checks rules.
pub fn rule_params(m: Manifest) -> Manifest { m.param("rule", "one rule's id, or empty for all", "").param("path", "directory or glob", "").param("limit", "rows", 200u64) }
type Here<'a> = Box<dyn Fn(&str) -> bool + Sync + 'a>;

impl AnalysisContext<'_> {
    /// The rules of this kind that were asked for, each with where it holds.
    pub fn rules(&self, kind: impl Fn(&crate::toml_value::Rule) -> bool) -> Result<Vec<(&crate::toml_value::Rule, Here<'_>)>> {
        let only = self.params.str("rule");
        self.config.rules.iter().filter(|r| kind(r) && (only.is_empty() || r.id == only)).map(|r| {
            let list = |v: &[String]| v.iter().map(|p| self.within(p)).collect::<Result<Vec<_>>>().map_err(|e| Error::invalid(format!("rule {}: {e}", r.id)));
            let (ok, yes, no) = (self.within(self.params.str("path"))?, list(&r.paths)?, list(&r.except)?);
            Ok((r, Box::new(move |p: &str| ok(p) && (yes.is_empty() || yes.iter().any(|f| f(p))) && !no.iter().any(|f| f(p))) as Here<'_>))
        }).collect()
    }
    pub fn shared<T: Any + Send + Sync>(&self, key: &str, make: impl FnOnce() -> Result<T>) -> Result<Arc<T>> { self.memo.get(key, make) }
    /// Runs the parts of this report. Each gets those of this report's
    /// parameters that it declares, and `extra` on top of them.
    pub fn parts(&self, extra: &[(&str, Value)]) -> Vec<Part> {
        let all: Vec<(Manifest, bool)> = self.analyses.iter().map(|a| (a.manifest(), a.applies(self.config))).collect();
        let ids = choose(self.config.compose.get(self.id), all.iter().filter(|m| m.0.part_of.iter().any(|p| p == self.id)).map(|m| m.0.id.clone()));
        ids.into_iter().filter_map(|id| {
            let Some((m, applies)) = all.iter().find(|m| m.0.id == id) else {
                let e = Error::not_found(format!("analysis `{id}`; if a plugin provides it, is this project trusted?"));
                return Some(Part { id, manifest: None, result: Err(e) });
            };
            // Such as `rules` where the project has none.
            if !applies { return None; }
            let mut p = serde_json::Map::new();
            for (k, v) in self.params.0.iter().map(|(k, v)| (k.as_str(), v)).chain(extra.iter().map(|(k, v)| (*k, v))) {
                if m.params.iter().any(|x| x.name == k) { p.insert(k.into(), v.clone()); }
            }
            Some(Part { result: (self.run)(&id, Value::Object(p)), manifest: Some(m.clone()), id })
        }).collect()
    }
    /// One list of what all parts found, and what they had to say about it.
    pub fn merged(&self, extra: &[(&str, Value)], keep: &dyn Fn(&Manifest, &Finding) -> bool) -> (Vec<Finding>, Vec<String>) {
        let (mut items, mut notes) = (vec![], vec![]);
        for p in self.parts(extra) {
            items.extend(p.failure());
            let (Some(m), Ok(r)) = (&p.manifest, p.result) else { continue };
            let Shape::Findings { items: v } = r.shape else {
                items.push(failed(&m.id, format!("`{}` does not return findings, so `{}` cannot use it", m.id, self.id)));
                continue;
            };
            items.extend(v.into_iter().filter(|f| keep(m, f)));
            notes.extend(r.notes);
        }
        (items, notes)
    }
}
