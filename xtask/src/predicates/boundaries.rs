//! Allowed dependencies between predicate modules within a crate.
//! Rows are topologically ordered: each module may name only earlier peers.
use super::Scan;

const INCREMENTAL: &[(&str, &[&str])] = &[
    ("reads", &[]),
    ("partitions", &[]),
    ("reverse", &[]),
    ("observations", &["reads"]),
    ("adjacency", &["reads"]),
    ("snapshot", &["partitions"]),
    ("storage", &["partitions"]),
    ("domain", &["observations", "reads"]),
    ("closure", &["observations", "partitions", "reads"]),
    (
        "refresh",
        &["domain", "partitions", "reads", "reverse", "storage"],
    ),
    (
        "compare",
        &[
            "closure",
            "domain",
            "observations",
            "reads",
            "reverse",
            "partitions",
        ],
    ),
];

pub(super) fn check(file: &str, scan: &Scan, errors: &mut Vec<String>) {
    let query = file.strip_prefix("crates/query/src/");
    let path = query.unwrap_or(file);
    if path.starts_with("vocabulary/incremental") && scan.inline_module {
        errors.push("incremental submodules require a separate classified file".into());
    }
    if scan.glob
        && (path.starts_with("vocabulary/incremental")
            || path.starts_with("vocabulary/derived")
            || path.starts_with("vocabulary/registry")
            || matches!(
                path,
                "vocabulary/entities.rs"
                    | "vocabulary/schema.rs"
                    | "crates/engine/src/predicate.rs"
                    | "crates/engine/src/predicate_store.rs"
                    | "crates/engine/src/file_epoch.rs"
            ))
    {
        errors.push("predicate modules must import dependencies explicitly".into());
    }
    // Several types are imported by the parent orchestrator. Count a path
    // through that import (including `super::Domain as Index`) as a peer edge.
    if let Some(unit) = path
        .strip_prefix("vocabulary/incremental/")
        .and_then(|s| s.strip_suffix(".rs"))
    {
        let Some((_, allowed)) = INCREMENTAL.iter().find(|(name, _)| *name == unit) else {
            errors.push(format!("classify incremental module `{unit}` in xtask"));
            return;
        };
        for &(other, _) in INCREMENTAL {
            let through_parent = match other {
                "domain" => scan.calls.contains("Domain"),
                "partitions" => scan.calls.contains("Partitions"),
                "reads" => scan.calls.contains("Reads") || scan.calls.contains("Local"),
                "reverse" => scan.calls.contains("Reverse"),
                _ => false,
            };
            if other != unit
                && (through_parent || scan.modules.contains(other))
                && !allowed.contains(&other)
            {
                errors.push(format!("incremental `{unit}` may not depend on `{other}`"));
            }
        }
    }
    let mut forbid = |names: &[&str], reason: &str| {
        for &name in names {
            if scan.modules.contains(name) {
                errors.push(format!("`{name}`: {reason}"));
            }
        }
    };
    if path.starts_with("vocabulary")
        || matches!(path, "compile.rs" | "world.rs" | "dependencies.rs")
    {
        forbid(
            &["ask", "answer", "project_rules", "predicates"],
            "request handling and presentation depend on query services",
        );
    }
    if path.starts_with("vocabulary/incremental")
        || path.starts_with("vocabulary/derived")
        || matches!(path, "vocabulary/schema.rs" | "vocabulary/entities.rs")
    {
        forbid(
            &["registry", "declared", "project"],
            "shared predicate code cannot depend on registration or legacy adapters",
        );
    }
    if path.starts_with("vocabulary/incremental") {
        forbid(
            &["derived", "compile", "syntax", "world", "repair", "topics"],
            "incremental evaluation accepts checked plans",
        );
    }
    if matches!(
        path,
        "compile.rs"
            | "world.rs"
            | "plan.rs"
            | "fast.rs"
            | "relation.rs"
            | "sets.rs"
            | "net.rs"
            | "check.rs"
            | "syntax.rs"
    ) {
        forbid(
            &["vocabulary"],
            "the query language and execution kernel must remain supplier-independent",
        );
    }
    let restricted: &[&str] = match path {
        "vocabulary/incremental/storage.rs" => &[
            "Setting",
            "Update",
            "Database",
            "Relation",
            "CodeGraph",
            "RowIndex",
            "Checked",
            "Plan",
        ],
        "vocabulary/incremental/reads.rs" => &[
            "Setting",
            "Update",
            "Database",
            "CodeGraph",
            "FactsView",
            "RowIndex",
        ],
        "vocabulary/incremental/partitions.rs" | "vocabulary/incremental/reverse.rs" => &[
            "Setting",
            "Update",
            "CodeGraph",
            "RowIndex",
            "Database",
            "FactsView",
            "Val",
            "Checked",
        ],
        "vocabulary/incremental/snapshot.rs" => {
            &["Update", "PredicateSlot", "FactsView", "Checked"]
        }
        "vocabulary/incremental/observations.rs" => &[
            "Setting",
            "Update",
            "Domain",
            "Groups",
            "Partitions",
            "FactsView",
        ],
        "vocabulary/derived/resident.rs" => &[
            "Derived", "Checked", "Plan", "Database", "evaluate", "compile", "complete", "Supplier",
        ],
        "vocabulary/registry/registration.rs" => &[
            "Database",
            "Setting",
            "PredicateBatch",
            "produce",
            "cached_batch",
            "publish_predicate",
        ],
        "crates/analysis/history/src/pairs.rs" => {
            &["Report", "Shape", "Manifest", "PredicateSlot", "FactKey"]
        }
        "crates/plugin-host/src/inputs.rs" => &[
            "Report",
            "Shape",
            "PredicateSlot",
            "FactKey",
            "cached_batch",
            "PredicateBatch",
        ],
        "crates/module-api/src/batch.rs" => &[
            "Report",
            "Shape",
            "Manifest",
            "GraphDelta",
            "FileProjection",
            "FactKey",
            "FactStore",
        ],
        "vocabulary/derived/definition.rs" => &[
            "Database",
            "Setting",
            "RowIndex",
            "FactKey",
            "PredicateSlot",
            "complete",
            "evaluate",
        ],
        "vocabulary/derived/product.rs" => &[
            "Derived",
            "Checked",
            "PredicateSlot",
            "kept_by_content",
            "complete",
        ],
        "vocabulary/schema.rs" => &[
            "Setting",
            "Database",
            "AnalysisContext",
            "Registry",
            "PredicateBatch",
            "CodeGraph",
        ],
        "vocabulary/entities.rs" => &[
            "Words",
            "Registry",
            "PredicateBatch",
            "Database",
            "AnalysisContext",
        ],
        "predicates/inspect.rs" => &[
            "GraphPredicate",
            "compute",
            "produce",
            "cached_batch",
            "FileProjection",
        ],
        "predicates.rs" => &["Shape", "json", "Assertion"],
        "crates/engine/src/predicate_store.rs" => &[
            "CodeGraph",
            "GraphDelta",
            "FileEpoch",
            "FileProjection",
            "PredicateBatch",
            "PredicateSchema",
        ],
        "crates/engine/src/file_epoch.rs" => &[
            "FactKey",
            "FactStore",
            "PredicateSlot",
            "FileProjection",
            "PredicateBatch",
            "get_many",
            "put_many",
        ],
        "crates/engine/src/predicate.rs" => {
            &["GraphDelta", "FileEpoch", "PredicateSlot", "cache_key"]
        }
        _ => &[],
    };
    for &name in restricted {
        if scan.calls.contains(name) {
            errors.push(format!("`{name}` is outside this module's responsibility"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::visit::Visit;
    fn check_source(path: &str, source: &str) -> Vec<String> {
        let mut scan = Scan::default();
        scan.visit_file(&syn::parse_file(source).unwrap());
        let mut errors = vec![];
        check(&format!("crates/query/src/{path}.rs"), &scan, &mut errors);
        errors
    }
    #[test]
    fn allowed_edges_cannot_form_cycles() {
        let mut earlier = std::collections::BTreeSet::new();
        for &(name, deps) in INCREMENTAL {
            for dep in deps {
                assert!(earlier.contains(dep), "{name} -> {dep}");
            }
            assert!(earlier.insert(name));
        }
    }
    #[test]
    fn forbids_reverse_edges_and_unclassified_modules() {
        let unit = "vocabulary/incremental/observations";
        assert!(check_source(unit, "use super::reads::Local;").is_empty());
        for code in [
            "use super::domain::Domain as Index;",
            "use super::Reverse as Index;",
            "use super::{compare as cmp};",
            "fn x(){super::closure::run();}",
            "use super::*;",
            "mod hidden { fn run(){} }",
        ] {
            assert!(!check_source(unit, code).is_empty(), "{code}");
        }
        assert!(!check_source("vocabulary/incremental/extra", "").is_empty());
    }
    #[test]
    fn catches_request_storage_and_rendering_leaks() {
        for (unit, code) in [
            (
                "vocabulary/derived",
                "use crate::{answer::named as verify};",
            ),
            (
                "vocabulary/derived/definition",
                "fn f(){crate::ask::read();}",
            ),
            ("vocabulary/incremental/storage", "fn persist(s:&Setting){}"),
            (
                "vocabulary/incremental/partitions",
                "fn new(g:&CodeGraph){}",
            ),
            (
                "vocabulary/incremental/compare",
                "use super::super::registry::domain;",
            ),
            ("vocabulary/derived/resident", "fn get(){d.evaluate();}"),
            (
                "vocabulary/registry/registration",
                "fn load(){a.produce();}",
            ),
            ("predicates/inspect", "fn render(){p.produce();}"),
            ("fast", "use crate::vocabulary::Supplier;"),
        ] {
            assert!(!check_source(unit, code).is_empty(), "{unit}");
        }
        let mut scan = Scan::default();
        scan.visit_file(&syn::parse_file("fn delta(){store.put_many();}").unwrap());
        let mut errors = vec![];
        check("crates/engine/src/file_epoch.rs", &scan, &mut errors);
        assert_eq!(errors.len(), 1);
    }
}
