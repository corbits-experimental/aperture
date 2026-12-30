//! Inspect declared schemas or the evidence behind one predicate.
use aperture_model::*;
use aperture_module_api::*;
mod inspect;

pub struct Predicates(pub Vec<GraphPredicate>);
impl Analysis for Predicates {
    fn manifest(&self) -> Manifest {
        let mut m = Manifest::new(
            "predicates",
            "Which typed facts can I query, and what evidence supports them?",
        )
        .group("search")
        .param("name", "predicate to inspect; empty lists schemas", "")
        .about()
        .param(
            "previous",
            "check the installed predicate against a previous schema JSON from the catalog; name defaults to the schema name",
            serde_json::Value::Null,
        )
        .param("limit", "maximum assertions to show", 100u64);
        m.predicates = self.0.iter().map(|p| p.schema.clone()).collect();
        m
    }
    fn import_filter(&self, name: &str) -> Option<ImportFilter> {
        self.0.iter().find(|p| p.schema.name == name)?.import_local
    }
    fn graph_local(&self, name: &str) -> bool {
        self.snapshot_safe(name)
    }
    fn snapshot_safe(&self, name: &str) -> bool {
        self.0.iter().any(|p| p.schema.name == name)
    }
    fn produce(&self, cx: &AnalysisContext, schema: &PredicateSchema) -> Result<PredicateBatch> {
        let p = self
            .0
            .iter()
            .find(|p| p.schema.name == schema.name)
            .ok_or_else(|| Error::invalid("unknown language predicate"))?;
        (p.compute)(&*cx.graph()?, cx.progress)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        inspect::report(cx)
    }
}
