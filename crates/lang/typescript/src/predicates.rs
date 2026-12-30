//! File relations from resolved import edges. The incremental filter and
//! inspection must agree on membership, including uncertain links.
use aperture_model::*;
use aperture_module_api::{GraphPredicate, ImportFilter};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

fn filter(g: &CodeGraph, e: &Edge<'_>, prefix: &str) -> Option<bool> {
    (e.kind == EdgeKind::Imports
        && e.best()
        && e.detail().starts_with(prefix)
        && g.at(e.from).kind == NodeKind::File
        && matches!(g.at(e.from).lang(), "typescript" | "javascript")
        && g.at(e.to).kind == NodeKind::File)
        .then(|| e.confidence() > Confidence::Heuristic)
}
fn reexport(g: &CodeGraph, e: &Edge<'_>) -> Option<bool> {
    filter(g, e, "re-export:")
}
fn type_import(g: &CodeGraph, e: &Edge<'_>) -> Option<bool> {
    filter(g, e, "type-only:")
}

pub(super) fn predicates() -> Vec<GraphPredicate> {
    let mut exports =
        PredicateSchema::new("typescript.reexport", "reexports", &["file", "file"], None);
    exports.version = 2;
    exports.endpoints = vec!["exporter".into(), "origin".into()];
    let mut imports = PredicateSchema::new(
        "typescript.type_import",
        "imports_type_only",
        &["file", "file"],
        None,
    );
    imports.endpoints = vec!["importer".into(), "origin".into()];
    for schema in [&mut exports, &mut imports] {
        use Scalar::*;
        schema.fields = [
            ("language", Text),
            ("origin_language", Text),
            ("mechanism", Text),
            ("names", Text),
            ("wildcard", Boolean),
            ("path", Text),
            ("line", Integer),
            ("start", Integer),
            ("end", Integer),
            ("view", Text),
            ("confidence", Text),
            ("occurrences", Integer),
        ]
        .map(|(k, v)| (k.into(), v))
        .into();
    }
    vec![
        GraphPredicate {
            schema: exports,
            import_local: Some(reexport),
            compute: |g, p| {
                relations(
                    g,
                    p,
                    reexport,
                    "resolved TypeScript and JavaScript re-exports between project files",
                )
            },
        },
        GraphPredicate {
            schema: imports,
            import_local: Some(type_import),
            compute: |g, p| {
                relations(
                    g,
                    p,
                    type_import,
                    "resolved type-only import declarations between project files; excludes mixed imports",
                )
            },
        },
    ]
}

fn relations(
    g: &CodeGraph,
    progress: &Progress,
    accept: ImportFilter,
    scope: &str,
) -> Result<PredicateBatch> {
    let mut rows = vec![];
    for (i, n) in g
        .files()
        .filter(|(_, n)| matches!(n.lang(), "typescript" | "javascript"))
    {
        progress.check()?;
        let mut pairs = BTreeMap::new();
        for (e, j) in g.out(i) {
            if let Some(certain) = accept(g, &e) {
                pairs.entry(j).or_insert_with(Vec::new).push((e, certain));
            }
        }
        for (j, sites) in pairs {
            let origin = g.at(j);
            let mut row = Assertion::new(vec![n.path().into(), origin.path().into()], ());
            let mut spans = BTreeSet::new();
            let mut names = BTreeSet::new();
            for (e, _) in &sites {
                spans.insert((e.path(), e.start, e.end));
                // The graph records original names, not local aliases. A star
                // also represents namespace syntax.
                let (_, detail) = e.detail().split_once(':').unwrap();
                names.extend(detail.split(',').filter(|s| !s.is_empty()));
                row.evidence.insert(format!(
                    "{}:{} [{}..{}] {} {:?} {} -> {}",
                    e.path(),
                    e.line,
                    e.start,
                    e.end,
                    e.view().as_str(),
                    e.confidence(),
                    e.detail(),
                    origin.path()
                ));
            }
            let &(e, certain) = sites
                .iter()
                .min_by_key(|(e, _)| (Reverse(e.confidence()), e.path(), e.start, e.end, e.view()))
                .unwrap();
            row.certain = certain;
            row.fields = [
                ("language".into(), n.lang().into()),
                ("origin_language".into(), origin.lang().into()),
                (
                    "mechanism".into(),
                    e.detail().split_once(':').unwrap().0.into(),
                ),
                ("wildcard".into(), names.contains("*").into()),
                (
                    "names".into(),
                    names.into_iter().collect::<Vec<_>>().join(",").into(),
                ),
                ("path".into(), e.path().into()),
                ("line".into(), e.line.into()),
                ("start".into(), e.start.into()),
                ("end".into(), e.end.into()),
                ("view".into(), e.view().as_str().into()),
                (
                    "confidence".into(),
                    format!("{:?}", e.confidence()).to_ascii_lowercase().into(),
                ),
                ("occurrences".into(), spans.len().into()),
            ]
            .into();
            rows.push(row);
        }
    }
    Ok(PredicateBatch::complete(scope, rows))
}
