//! Render schemas or checked assertions without invoking producer callbacks directly.
use aperture_model::{Report, Result, Shape};
use aperture_module_api::AnalysisContext;
use serde_json::json;
pub(super) fn report(cx: &AnalysisContext) -> Result<Report> {
    let name = cx.params.str("name");
    if name.is_empty() {
        let mut rows = vec![];
        for a in cx.analyses {
            let m = a.manifest();
            for schema in m.predicates {
                rows.push(vec![
                    json!(schema.name),
                    json!(schema.word),
                    json!(m.id),
                    json!(schema),
                    json!(a.snapshot_safe(&schema.name)),
                    json!(m.params),
                ]);
            }
        }
        return Ok(Report::new(
            "Predicate schemas",
            Shape::Table {
                columns: [
                    "predicate",
                    "word",
                    "producer",
                    "schema",
                    "historical",
                    "parameters",
                ]
                .map(String::from)
                .into(),
                rows,
            },
        ));
    }
    let batch = cx.predicate(name, &Default::default(), false)?;
    let limit = cx.params.usize("limit");
    let rows = batch
        .rows
        .iter()
        .take(limit)
        .map(|r| {
            vec![
                json!(r.key),
                r.value.clone(),
                json!(r.fields),
                json!(r.certain),
                json!(r.evidence),
            ]
        })
        .collect();
    let mut r = Report::new(
        name,
        Shape::Table {
            columns: ["key", "value", "fields", "certain", "evidence"]
                .map(String::from)
                .into(),
            rows,
        },
    )
    .note(batch.scope.clone());
    if batch.reused {
        r = r.note("reused producer batch");
    }
    r.omitted = batch.rows.len().saturating_sub(limit) as u64;
    Ok(r)
}
