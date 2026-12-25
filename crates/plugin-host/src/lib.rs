//! Runs analyses written in any language as separate processes.
//!
//! See `aperture-sidecar` for how processes are run and contained. Plugins run
//! with the user's rights, so callers must only load ones the user approved.

use aperture_model::*;
use aperture_module_api::toml_value::Plugin;
use aperture_module_api::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub const PROTOCOL: u32 = 1;

pub struct External { spec: Plugin, root: PathBuf, manifest: Manifest }
impl External {
    /// Starts the plugin once to ask what it does.
    pub fn load(root: &Path, spec: Plugin) -> Result<Self> {
        let v = call(root, &spec, &json!({ "protocol": PROTOCOL, "op": "manifest" }), &Progress::default())?;
        let manifest: Manifest = serde_json::from_value(v.get("manifest").cloned().unwrap_or(Value::Null)).map_err(|e| fail(&spec, format!("bad manifest: {e}")))?;
        if manifest.id.is_empty() || !manifest.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') { return Err(fail(&spec, "its id may only use letters, digits and `-`")); }
        for r in &manifest.reads { if !READS.contains(&r.as_str()) { return Err(fail(&spec, format!("cannot read `{r}`; use {}", READS.join(", ")))); } }
        if let Some(k) = manifest.needs.keys().find(|k| READS.contains(&k.as_str())) { return Err(fail(&spec, format!("`{k}` in `needs` is the name of something it can read; use another"))); }
        let has = |p: &str| manifest.params.iter().any(|x| x.name == p);
        for (what, needs) in [("change", &["from", "to"][..]), ("commits", &["from", "to", "commits"])] {
            if manifest.reads.iter().any(|r| r == what) && !needs.iter().all(|p| has(p)) { return Err(fail(&spec, format!("to read `{what}` it must have the parameters {}", needs.join(", ")))); }
        }
        Ok(External { spec, root: root.into(), manifest })
    }
}
const READS: [&str; 8] = ["files", "symbols", "comments", "packages", "imports", "uses", "change", "commits"];
fn fail(p: &Plugin, e: impl std::fmt::Display) -> Error { Error::backend("plugin", format!("{}: {e}", p.name)) }

impl Analysis for External {
    fn manifest(&self) -> Manifest { self.manifest.clone() }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let mut data = serde_json::Map::new();
        let sizes = |s: &[aperture_store_api::LineCount]| json!(s.iter().map(|l| json!({ "path": l.path, "added": l.added, "deleted": l.deleted })).collect::<Vec<_>>());
        for r in &self.manifest.reads {
            if r == "change" {
                let c = cx.change()?;
                data.insert(r.clone(), json!({ "title": c.title, "from": c.from, "files": sizes(&c.sizes), "lines": c.lines, "symbols": c.all.symbols }));
                continue;
            }
            if r == "commits" {
                let all = cx.candidates()?;
                data.insert(r.clone(), all.list().iter().map(|c| json!({ "id": c.id, "author": c.commit.map(|c| &c.author), "time": c.commit.map(|c| c.time), "summary": c.commit.map(|c| &c.summary), "fix": c.fix, "files": sizes(c.sizes) })).collect());
                continue;
            }
            let g = cx.graph()?;
            let nodes = |k| json!(g.nodes().map(|n| n.1).filter(|n| n.kind == k).map(|n| n.row()).collect::<Vec<_>>());
            let edges = |f: &dyn Fn(EdgeKind) -> bool| json!(g.edges().filter(|e| f(e.kind)).map(|e| e.row()).collect::<Vec<_>>());
            data.insert(r.clone(), match r.as_str() {
                "files" => nodes(NodeKind::File), "symbols" => nodes(NodeKind::Symbol), "comments" => nodes(NodeKind::Comment), "packages" => nodes(NodeKind::Package),
                "imports" => edges(&|k| k == EdgeKind::Imports), _ => edges(&|k| k.is_use()),
            });
        }
        for (name, n) in &self.manifest.needs {
            let r = (cx.run)(&n.analysis, n.filled(&cx.params)).map_err(|e| fail(&self.spec, format!("it needs `{}`: {e}", n.analysis)))?;
            data.insert(name.clone(), serde_json::to_value(r).map_err(|e| fail(&self.spec, e))?);
        }
        let _step = cx.progress.step(format!("run the plugin {}", self.spec.name), 0);
        let v = call(&self.root, &self.spec, &json!({ "protocol": PROTOCOL, "op": "run", "params": cx.params.0, "data": data }), cx.progress)?;
        serde_json::from_value(v.get("report").cloned().unwrap_or(Value::Null)).map_err(|e| fail(&self.spec, format!("bad report: {e}")))
    }
}

fn call(root: &Path, p: &Plugin, req: &Value, progress: &Progress) -> Result<Value> {
    aperture_sidecar::call(root, &aperture_sidecar::Command { name: p.name.clone(), argv: p.command.clone(), timeout: p.timeout_seconds, raise: "timeout_seconds", output: p.output_mb }, req, progress)
}
