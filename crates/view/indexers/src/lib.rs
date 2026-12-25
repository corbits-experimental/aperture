//! Programs that write precise SCIP indexes, and how to start them.
//!
//! They build or load the project, so they may run its build scripts: only
//! start them in projects the user trusts.

use aperture_model::*;
use aperture_module_api::toml_value::IndexerConfig;
use aperture_module_api::*;
use std::path::{Path, PathBuf};

struct Known {
    id: &'static str,
    /// Any of these in the project root means that it applies.
    markers: &'static [&'static str],
    extensions: &'static [&'static str],
    args: &'static [&'static str],
}
const KNOWN: [Known; 4] = [
    Known { id: "rust-analyzer", markers: &["Cargo.toml"], extensions: &["rs"], args: &["scip", ".", "--output", "{output}", "--config-path", "{work}/rust-analyzer.json"] },
    Known { id: "scip-typescript", markers: &["tsconfig.json", "package.json"], extensions: &["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"], args: &["index", "--infer-tsconfig", "--output", "{output}"] },
    Known { id: "scip-python", markers: &["pyproject.toml", "setup.py", "setup.cfg", "requirements.txt"], extensions: &["py", "pyi"], args: &["index", ".", "--output", "{output}"] },
    Known { id: "scip-go", markers: &["go.mod"], extensions: &["go"], args: &["--output", "{output}"] },
];

/// Those that fit this project, and those the project names itself. The
/// project's own entry replaces a known one with the same name.
pub fn all(own: &[IndexerConfig]) -> Vec<std::sync::Arc<dyn Indexer>> {
    let mut v: Vec<std::sync::Arc<dyn Indexer>> = KNOWN.into_iter().filter(|k| !own.iter().any(|o| o.name == k.id)).map(|k| std::sync::Arc::new(k) as _).collect();
    v.extend(own.iter().map(|o| std::sync::Arc::new(Own(o.clone())) as _));
    v
}
fn fill(args: impl IntoIterator<Item = String>, work: &Path, output: &Path) -> Vec<String> {
    args.into_iter().map(|a| a.replace("{output}", &output.to_string_lossy()).replace("{work}", &work.to_string_lossy())).collect()
}
/// Like a shell would find it, but also in the project's `node_modules`.
fn find(root: &Path, program: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let dirs = std::env::var_os("PATH").unwrap_or_default();
    std::iter::once(root.join("node_modules/.bin")).chain(std::env::split_paths(&dirs)).filter(|d| d.is_absolute()).map(|d| d.join(program))
        .find(|p| p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
}

/// Directories with a file of this name, the root first.
fn projects(root: &Path, name: &str) -> Vec<String> {
    let (mut out, mut todo) = (vec![], vec![(root.to_path_buf(), String::new(), 0)]);
    while let Some((d, rel, deep)) = todo.pop() {
        let mut below: Vec<String> = vec![];
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            let Ok(t) = e.file_type() else { continue };
            if t.is_file() && n == name { out.push(if rel.is_empty() { ".".into() } else { rel.clone() }); }
            if t.is_dir() && deep < 5 && !n.starts_with('.') && !matches!(n.as_str(), "node_modules" | "dist" | "build" | "target" | "vendor") { below.push(n); }
        }
        todo.extend(below.into_iter().map(|n| (d.join(&n), if rel.is_empty() { n } else { format!("{rel}/{n}") }, deep + 1)));
    }
    out.sort_by_key(|p| (p != ".", p.clone()));
    out
}

impl Indexer for Known {
    fn id(&self) -> &str { self.id }
    fn covers(&self, path: &str) -> bool { path.rsplit_once('.').is_some_and(|(_, e)| self.extensions.contains(&e)) }
    fn applies(&self, root: &Path) -> bool { self.markers.iter().any(|m| root.join(m).is_file()) }
    fn command(&self, root: &Path, work: &Path, output: &Path) -> Result<Option<Vec<String>>> {
        let Some(p) = find(root, self.id) else { return Ok(None) };
        if self.id == "rust-analyzer" {
            // With its own target directory it neither waits for the user's
            // builds nor makes them start over.
            let c = serde_json::json!({ "cargo": { "targetDir": work.join("rust-analyzer-target") } });
            std::fs::write(work.join("rust-analyzer.json"), c.to_string())?;
        }
        let mut v = vec![p.to_string_lossy().into_owned()];
        // Alone it reads one project; a workspace has one in each package.
        if self.id == "scip-typescript" { let p = projects(root, "tsconfig.json"); if p.len() > 1 || p.first().is_some_and(|p| p != ".") { v.extend(["index".into(), "--output".into(), output.to_string_lossy().into_owned()]); v.extend(p); return Ok(Some(v)); } }
        v.extend(fill(self.args.iter().map(|a| a.to_string()), work, output));
        Ok(Some(v))
    }
}

struct Own(IndexerConfig);
impl Indexer for Own {
    fn id(&self) -> &str { &self.0.name }
    fn covers(&self, path: &str) -> bool { path.rsplit_once('.').is_some_and(|(_, e)| self.0.extensions.iter().any(|x| x.trim_start_matches('.') == e)) }
    fn applies(&self, _: &Path) -> bool { true }
    fn timeout(&self) -> u64 { self.0.timeout_seconds }
    fn command(&self, _: &Path, work: &Path, output: &Path) -> Result<Option<Vec<String>>> {
        if !self.0.command.iter().any(|a| a.contains("{output}")) { return Err(Error::invalid(format!("indexer {}: its command must contain {{output}}, the file to write", self.0.name))); }
        Ok(Some(fill(self.0.command.iter().cloned(), work, output)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_project_of_a_workspace() {
        let d = tempfile::tempdir().unwrap();
        for p in ["", "packages/b/", "packages/a/", "node_modules/x/", "packages/a/dist/"] { std::fs::create_dir_all(d.path().join(p)).unwrap(); std::fs::write(d.path().join(p).join("tsconfig.json"), "{}").unwrap(); }
        assert_eq!(projects(d.path(), "tsconfig.json"), [".", "packages/a", "packages/b"]);
    }
    #[test]
    fn finds_what_fits() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("go.mod"), "module x").unwrap();
        let own = IndexerConfig { name: "scip-python".into(), command: vec!["x".into(), "--to={output}".into()], extensions: vec![".py".into()], timeout_seconds: 5 };
        let v = all(&[own.clone()]);
        assert_eq!(v.iter().filter(|i| i.applies(d.path())).map(|i| i.id()).collect::<Vec<_>>(), ["scip-go", "scip-python"]);
        let i = v.iter().find(|i| i.id() == "scip-python").unwrap();
        assert!(i.covers("a/b.py") && !i.covers("a/py"));
        assert_eq!(i.command(d.path(), d.path(), Path::new("/o")).unwrap().unwrap(), ["x", "--to=/o"]);
        assert!(all(&[IndexerConfig { command: vec!["x".into()], ..own }]).last().unwrap().command(d.path(), d.path(), d.path()).is_err());
    }
}
