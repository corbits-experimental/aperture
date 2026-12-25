//! Reports that a project defines itself, in `[compose.<name>]`.

use aperture_model::*;
use aperture_module_api::toml_value::{Compose, Config};
use aperture_module_api::*;

pub struct Custom { id: String, question: String }
impl Custom {
    pub fn new(id: &str, c: &Compose) -> Self {
        Custom { id: id.into(), question: if c.question.is_empty() { format!("This project's own report of {}", c.parts.iter().flatten().chain(&c.add).cloned().collect::<Vec<_>>().join(", ")) } else { c.question.clone() } }
    }
}
impl Analysis for Custom {
    fn manifest(&self) -> Manifest {
        // No `history()`: parts that need it say so themselves.
        Manifest::new(&self.id, &self.question).param("path", "directory or glob", "").param("from", "revision to compare with, for parts that look at a change", "").param("to", "revision; empty for the files as they are now", "").param("limit", "rows per part", 30u64)
    }
    fn applies(&self, c: &Config) -> bool { c.compose.contains_key(&self.id) }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        Ok(Report::new(self.question.clone(), Shape::Sections { sections: cx.parts(&[]).into_iter().map(|p| match p.failure() { Some(f) => Report::findings(&p.id, vec![f], 1), None => p.result.unwrap() }).collect() }))
    }
}
