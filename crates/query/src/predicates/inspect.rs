//! Render schemas or checked assertions without invoking producer callbacks directly.
use aperture_model::{Error, PredicateSchema, Report, Result, Shape};
use aperture_module_api::AnalysisContext;
use serde_json::{Value, json};
pub(super) fn report(cx: &AnalysisContext) -> Result<Report> {
    let name = cx.params.str("name");
    if let Some(previous) = cx.params.0.get("previous").filter(|v| !v.is_null()) {
        return compatibility(cx, name, previous);
    }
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

/// Inspect declarations only: the project need not have the producer's inputs.
fn compatibility(cx: &AnalysisContext, name: &str, previous: &Value) -> Result<Report> {
    let old: PredicateSchema = match previous {
        Value::String(text) => serde_json::from_str(text),
        value => serde_json::from_value(value.clone()),
    }
    .map_err(|e| Error::invalid(format!("invalid `previous` predicate schema JSON: {e}")))?;
    if !name.is_empty() && name != old.name {
        return Err(Error::invalid(format!(
            "previous schema is for `{}`, expected `{name}`",
            old.name
        )));
    }
    let installed = cx
        .analyses
        .iter()
        .flat_map(|a| a.manifest().predicates)
        .find(|s| s.name == old.name)
        .ok_or_else(|| Error::invalid(format!("no installed predicate `{}`", old.name)))?;
    installed.check_evolution(&old)?;
    let migration = installed.version != old.version;
    let report = Report::new(
        "Predicate schema compatibility",
        Shape::Table {
            columns: [
                "predicate",
                "previous_version",
                "installed_version",
                "status",
            ]
            .map(String::from)
            .into(),
            rows: vec![vec![
                json!(installed.name),
                json!(old.version),
                json!(installed.version),
                json!(if migration {
                    "migration_required"
                } else {
                    "compatible"
                }),
            ]],
        },
    );
    Ok(if migration {
        report.note("The new version invalidates old assertion IDs. Migrate or regenerate assertions and references.")
    } else {
        report
    })
}
