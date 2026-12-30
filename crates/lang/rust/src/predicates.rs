//! Resolved Rust trait relationships. A site is a distinct source span.
use aperture_model::*;
use aperture_module_api::GraphPredicate;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn predicates() -> Vec<GraphPredicate> {
    let mut implementation = PredicateSchema::new(
        "rust.trait_impl",
        "implements_trait",
        &["type", "type"],
        None,
    );
    implementation.version = 2;
    implementation.endpoints = vec!["receiver".into(), "trait".into()];
    let mut bound =
        PredicateSchema::new("rust.supertrait", "has_supertrait", &["type", "type"], None);
    bound.endpoints = vec!["subtrait".into(), "supertrait".into()];
    for schema in [&mut implementation, &mut bound] {
        use Scalar::*;
        schema.fields = [
            ("type_name", Text),
            ("type_kind", Text),
            ("type_path", Text),
            ("type_line", Integer),
            ("trait_name", Text),
            ("trait_path", Text),
            ("trait_line", Integer),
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
            schema: implementation,
            import_local: None,
            compute: |g, p| relations(g, p, EdgeKind::Implements),
        },
        GraphPredicate {
            schema: bound,
            import_local: None,
            compute: |g, p| relations(g, p, EdgeKind::Extends),
        },
    ]
}

fn relations(g: &CodeGraph, progress: &Progress, kind: EdgeKind) -> Result<PredicateBatch> {
    let mut pairs = BTreeMap::new();
    for (i, n) in g.symbols().filter(|(_, n)| n.lang() == "rust") {
        progress.check()?;
        let is_type = |t| SymbolKind::parse(g.at(t).sub()).is_some_and(|k| k.is_type());
        if kind == EdgeKind::Extends && n.sub() != "trait" {
            continue;
        }
        for (edge, j) in g.out(i).filter(|(e, j)| {
            e.best() && e.kind == kind && g.at(*j).sub() == "trait" && g.at(*j).lang() == "rust"
        }) {
            let mut record = |t, confidence| {
                pairs
                    .entry((t, j))
                    .or_insert_with(Vec::new)
                    .push((edge, confidence))
            };
            if is_type(i) {
                record(i, edge.confidence());
            } else if n.sub() == "impl" {
                // Some views retain an impl node. Both links must resolve.
                for (target, t) in g.out(i).filter(|(e, t)| {
                    e.best()
                        && e.kind.is_use()
                        && *t != j
                        && g.at(*t).name() == n.name()
                        && is_type(*t)
                }) {
                    record(t, edge.confidence().min(target.confidence()));
                }
            }
        }
    }
    let mut rows = Vec::with_capacity(pairs.len());
    for ((i, j), sites) in pairs {
        progress.check()?;
        let (a, b) = (g.at(i), g.at(j));
        let mut row = Assertion::new(vec![a.id.to_string(), b.id.to_string()], ());
        let mut spans = BTreeSet::new();
        for (e, c) in &sites {
            spans.insert((e.path(), e.start, e.end));
            row.evidence.insert(format!(
                "{}:{} [{}..{}] {} {:?} {} {:?} {} ({}:{}) -> {} ({}:{})",
                e.path(),
                e.line,
                e.start,
                e.end,
                e.view().as_str(),
                c,
                a.sub(),
                kind,
                a.qname(),
                a.path(),
                a.line,
                b.qname(),
                b.path(),
                b.line
            ));
        }
        // Align all representative fields with the strongest witness for membership.
        let &(e, c) = sites
            .iter()
            .min_by_key(|(e, c)| (Reverse(*c), e.path(), e.start, e.end, e.view()))
            .unwrap();
        row.certain = c > Confidence::Heuristic;
        row.fields = [
            ("type_name".into(), a.name().into()),
            ("type_kind".into(), a.sub().into()),
            ("type_path".into(), a.path().into()),
            ("type_line".into(), a.line.into()),
            ("trait_name".into(), b.name().into()),
            ("trait_path".into(), b.path().into()),
            ("trait_line".into(), b.line.into()),
            ("path".into(), e.path().into()),
            ("line".into(), e.line.into()),
            ("start".into(), e.start.into()),
            ("end".into(), e.end.into()),
            ("view".into(), e.view().as_str().into()),
            (
                "confidence".into(),
                format!("{c:?}").to_ascii_lowercase().into(),
            ),
            ("occurrences".into(), spans.len().into()),
        ]
        .into();
        rows.push(row);
    }
    let scope = if kind == EdgeKind::Implements {
        "resolved Rust impl blocks with a project type and trait"
    } else {
        "direct resolved Rust supertrait bounds between project traits"
    };
    Ok(PredicateBatch::complete(scope, rows))
}
