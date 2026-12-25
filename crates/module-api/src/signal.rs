//! Measurements that a risk score is made of.
//!
//! A signal only measures. What a value means follows from comparing it with
//! the other files or commits of the same project, so signals need no common
//! unit, and none has to know the others. `[compose.risk]` and
//! `[compose.change-risk]` in `aperture.toml` say how much each counts.

use crate::*;

#[derive(Clone, Debug)]
pub struct SignalInfo {
    pub id: String,
    pub about: String,
    /// How much it counts unless the project says otherwise. Zero is shown
    /// without counting; `None` is not even measured.
    pub weight: Option<f64>,
}
impl SignalInfo {
    pub fn new(id: &str, about: &str, weight: Option<f64>) -> Self { SignalInfo { id: id.into(), about: about.into(), weight } }
}

/// A file with a past.
pub struct FileSubject<'a> { pub node: Node<'a>, /// Newest first, with the file's name at the time.
    pub touches: Vec<(usize, &'a aperture_store_api::FileChange)> }
/// Measures files.
pub trait FileSignal: Send + Sync {
    fn info(&self) -> SignalInfo;
    /// One value per file, higher for more risk; NaN if unknown.
    fn measure(&self, cx: &AnalysisContext, past: &Past, files: &[FileSubject]) -> Result<Vec<f64>>;
}
/// Measures changes, each by what was known when it was made.
pub trait ChangeSignal: Send + Sync {
    fn info(&self) -> SignalInfo;
    /// One value per change, higher for more risk; NaN if unknown. The changes
    /// come oldest first.
    fn measure(&self, cx: &AnalysisContext, changes: &[Candidate]) -> Result<Vec<f64>>;
}

/// Which files and symbols are tests.
#[derive(Default)]
pub struct Tests { pub yes: Option<globset::GlobSet>, pub no: Option<globset::GlobSet>, pub languages: Vec<Arc<dyn LanguageModule>> }
impl Tests {
    pub fn new(c: &toml_value::TestFiles, languages: Vec<Arc<dyn LanguageModule>>) -> Result<Self> {
        let set = |v: &[String]| -> Result<Option<globset::GlobSet>> {
            if v.is_empty() { return Ok(None); }
            let mut b = globset::GlobSetBuilder::new();
            for p in v { b.add(globset::Glob::new(p).map_err(|e| Error::invalid(format!("[tests] {e}")))?); }
            b.build().map(Some).map_err(|e| Error::invalid(format!("[tests] {e}")))
        };
        Ok(Tests { yes: set(&c.paths)?, no: set(&c.except)?, languages })
    }
    /// By the project's own word, else by the usual naming of any language.
    pub fn file(&self, path: &str) -> bool {
        if self.no.as_ref().is_some_and(|g| g.is_match(path)) { return false; }
        self.yes.as_ref().is_some_and(|g| g.is_match(path)) || is_test(path)
    }
    /// A test, or code that only tests use, also when it stands beside the code.
    pub fn symbol(&self, n: &Node<'_>) -> bool { self.file(n.path()) || self.languages.iter().any(|l| l.id() == n.lang() && l.is_test(n)) }
}
/// Is this a file of tests, by the usual naming of any language?
fn is_test(path: &str) -> bool {
    let f = path.rsplit('/').next().unwrap_or(path);
    let stem = f.split('.').next().unwrap_or(f);
    path.split('/').any(|s| matches!(s, "test" | "tests" | "__tests__" | "testdata" | "spec" | "e2e")) || f.contains(".test.") || f.contains(".spec.") || stem.ends_with("_test") || stem.ends_with("_tests") || stem.starts_with("test_") || stem == "tests" || stem == "conftest"
}
