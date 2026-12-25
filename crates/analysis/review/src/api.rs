//! Changes to what others may rely on.

use crate::titled;
use aperture_model::*;
use aperture_module_api::*;
use std::collections::BTreeSet;

/// Uses outside the change itself, by file.
fn outside(g: &CodeGraph, i: usize, changed: &BTreeSet<&str>) -> (usize, BTreeSet<String>) {
    let v: Vec<Edge<'_>> = g.inc(i).filter(|e| e.0.kind.is_use() && !changed.contains(e.0.path())).map(|e| e.0).collect();
    (v.len(), v.iter().map(|e| e.path().to_string()).collect())
}
fn breaks(t: &Tests, g: &CodeGraph, c: &Change, limit: usize) -> Report {
    let changed: BTreeSet<&str> = c.all.files.iter().map(|f| f.path.as_str()).collect();
    let gone: BTreeSet<(&str, &str)> = c.all.symbols.iter().filter(|s| s.change == "removed").map(|s| (s.path.as_str(), s.name.as_str())).collect();
    let mut items = vec![];
    for s in c.all.symbols.iter().filter(|s| s.was_exported && !t.file(&s.path) && !SymbolKind::parse(&s.kind).is_some_and(|k| matches!(k, SymbolKind::Module | SymbolKind::Impl))) {
        let i = s.id.and_then(|i| g.idx(i));
        if i.is_some_and(|i| t.symbol(&g.at(i))) { continue; }
        // `pub(crate)` and the like: only uses that were left behind matter.
        let local = s.before.starts_with("pub(");
        // Its owner says it already.
        if s.change == "removed" && s.name.rsplit_once('.').is_some_and(|(o, _)| gone.contains(&(s.path.as_str(), o))) { continue; }
        let at = Location { id: s.id, path: s.path.clone(), line: s.line.unwrap_or(0) };
        let (n, files) = i.map(|i| outside(g, i, &changed)).unwrap_or_default();
        if local && n == 0 { continue; }
        let used = if n == 0 { "nothing outside this change uses it here".to_string() } else { format!("{n} uses in {} files that this change does not touch, such as {}", files.len(), files.iter().next().unwrap()) };
        let (rule, severity, message) = match s.change.as_str() {
            "removed" => ("removed", Severity::Error, format!("{} {} was removed", s.kind, s.name)),
            "renamed" => ("renamed", Severity::Error, format!("{} {} is now called {}", s.kind, s.old_name.as_deref().unwrap_or(""), s.name)),
            "moved" => ("moved", Severity::Warning, format!("{} {} moved here from {}", s.kind, s.name, s.old_path.as_deref().unwrap_or(""))),
            "modified" if s.old_path.is_some() => ("moved", Severity::Warning, format!("{} {} moved here from {} and was edited", s.kind, s.name, s.old_path.as_deref().unwrap_or(""))),
            "signature" => ("signature", if n > 0 { Severity::Error } else { Severity::Warning }, format!("{} changed from `{}` to `{}`; {used}", s.name, s.before, s.after)),
            _ => continue,
        };
        items.push(Finding::new(format!("api-{rule}"), severity, at, message, format!("{:016x}", stable_hash_parts(&["api", rule, &s.path, &s.name, &s.before, &s.after]))));
    }
    Report::findings("Changes to exported symbols", items, limit)
}

pub struct ApiChanges;
impl Analysis for ApiChanges {
    fn manifest(&self) -> Manifest { Manifest::new("api-changes", "Which exported symbols did this change remove, rename, move or give another signature?").group("change").words("breaking change,removed export,signature,semver").of_change().param("limit", "rows", 200u64).part_of("review") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (c, g) = (cx.change()?, cx.graph()?);
        Ok(titled(cx, &c, breaks(cx.tests, &g, &c, cx.params.usize("limit"))))
    }
}
