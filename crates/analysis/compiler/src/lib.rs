//! Findings that only a language's own compiler can give. The question goes
//! through [`AnalysisContext::ask_language`], as it would for any project's
//! own analysis; here it only gets a place among the reports.

use aperture_model::*;
use aperture_module_api::*;
use serde_json::json;

/// Statements that start a promise and leave it to itself: whoever comes after
/// does not wait for it, and its failure is reported nowhere near.
pub struct FloatingPromises;
impl Analysis for FloatingPromises {
    fn manifest(&self) -> Manifest {
        Manifest::new("floating-promises", "Which promises does nobody wait for, or handle the failure of? Asks the project's TypeScript compiler.")
            .group("search").words("await,async,unhandled,no-floating-promises,forgotten")
            .param("path", "file, directory or glob", ".").param("limit", "rows", 200u64)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let path = match cx.params.str("path") { "" => ".", p => p };
        let v = (cx.ask_language)("typescript", "floating", json!({ "path": path }))?;
        let list = |k: &str| v[k].as_array().cloned().unwrap_or_default();
        let items = list("floating").into_iter().map(|f| {
            let at = Location::of(f["path"].as_str().unwrap_or(""), f["line"].as_u64().unwrap_or(0) as u32);
            let text = cx.files.source(&at.path).and_then(|s| Some(s.lines().nth(at.line.max(1) as usize - 1)?.trim().to_string())).unwrap_or_default();
            let id = format!("{}:{text}", at.path);
            Finding::new("floating-promise", Severity::Warning, at, format!("nobody waits for {} or handles its failure; `await` it, add `.catch(…)`, or write `void` before it if that is meant", f["what"].as_str().unwrap_or("a promise")), id)
        });
        let mut r = Report::findings("Promises nobody handles", items, cx.params.usize("limit"));
        let left = list("skipped");
        if let Some(s) = left.first() { r = r.note(format!("{} files could not be checked, such as {}: {}", left.len(), s["path"].as_str().unwrap_or(""), s["why"].as_str().unwrap_or(""))); }
        Ok(r)
    }
}
