//! Allowed dependencies between predicate modules within a crate.
//! Rows are topologically ordered: each module may name only earlier peers.
use super::Scan;

const DERIVED: &[(&str, &[&str])] = &[
    ("resident", &[]),
    ("product", &[]),
    ("join", &[]),
    ("persistence", &["join"]),
    ("yielding", &["persistence"]),
    ("structured", &["yielding"]),
    ("definition", &["structured"]),
];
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
    let records = path == "vocabulary/records.rs" || path.starts_with("vocabulary/records/");
    let syntax = path == "syntax.rs" || path.starts_with("syntax/");
    if let Some(unit) = path
        .strip_prefix("vocabulary/derived/")
        .and_then(|s| s.strip_suffix(".rs"))
    {
        let Some((_, allowed)) = DERIVED.iter().find(|(name, _)| *name == unit) else {
            errors.push(format!("classify derived module `{unit}` in xtask"));
            return;
        };
        for &(other, _) in DERIVED {
            // The parent imports Product.
            let via_parent = other == "product" && scan.calls.contains("Product");
            if other != unit
                && (scan.modules.contains(other) || via_parent)
                && !allowed.contains(&other)
            {
                errors.push(format!("derived `{unit}` may not depend on `{other}`"));
            }
        }
    }
    if records
        && !matches!(
            path,
            "vocabulary/records.rs" | "vocabulary/records/native.rs"
        )
    {
        errors.push(format!("classify assertion module `{path}` in xtask"));
    }
    if path.starts_with("vocabulary/derived/") && scan.modules.contains("postcard") {
        errors.push("derived persistence uses the shared checkpoint codec".into());
    }
    if (path.starts_with("vocabulary/incremental")
        || path.starts_with("vocabulary/derived")
        || records
        || path == "vocabulary/checkpoint.rs")
        && scan.inline_module
    {
        errors.push("predicate submodules require a separate classified file".into());
    }
    if scan.glob
        && (path.starts_with("vocabulary/incremental")
            || path.starts_with("vocabulary/derived")
            || path == "vocabulary/checkpoint.rs"
            || path.starts_with("vocabulary/registry")
            || records
            || matches!(path, "syntax/bindings.rs" | "ask/temporal.rs")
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
        // Refresh may request a restore, but only storage decodes checkpoints.
        if unit != "storage" {
            for name in ["postcard", "PredicateSlot", "Checkpoint"] {
                if scan.calls.contains(name) {
                    errors.push(format!("`{name}` belongs in incremental storage"));
                }
            }
        }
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
        || syntax
        || matches!(path, "compile.rs" | "world.rs" | "dependencies.rs")
    {
        forbid(
            &["ask", "answer", "project_rules", "predicates"],
            "request handling and presentation depend on query services",
        );
    }
    if path.starts_with("vocabulary/incremental")
        || path.starts_with("vocabulary/derived")
        || records
        || matches!(path, "vocabulary/schema.rs" | "vocabulary/entities.rs")
    {
        forbid(
            &["registry", "declared", "project"],
            "shared predicate code cannot depend on registration or legacy adapters",
        );
    }
    if records {
        forbid(
            &["derived", "incremental", "compile", "syntax"],
            "record projection accepts checked assertions",
        );
    }
    if path == "ask/temporal.rs" {
        forbid(
            &["answer", "registry", "incremental", "derived", "records"],
            "temporal comparisons use the snapshot and relation interfaces",
        );
    }
    if path.starts_with("vocabulary/incremental") {
        forbid(
            &[
                "derived", "records", "compile", "syntax", "world", "repair", "topics",
            ],
            "incremental evaluation accepts checked plans",
        );
    }
    if syntax
        || matches!(
            path,
            "compile.rs"
                | "world.rs"
                | "plan.rs"
                | "fast.rs"
                | "relation.rs"
                | "sets.rs"
                | "net.rs"
                | "check.rs"
        )
    {
        forbid(
            &["vocabulary"],
            "the query language and execution kernel must remain supplier-independent",
        );
    }
    let restricted: &[&str] = match path {
        "syntax/bindings.rs" => &[
            "Checked",
            "Plan",
            "Database",
            "Setting",
            "PredicateBatch",
            "Supplier",
        ],
        "ask/temporal.rs" => &[
            "PredicateBatch",
            "PredicateSlot",
            "FactsView",
            "cached_batch",
            "produce",
        ],
        "vocabulary/records.rs" => &[
            "complete",
            "PredicateBatch",
            "Supplier",
            "Registry",
            "cached_batch",
            "produce",
        ],
        "vocabulary/records/native.rs" => &[
            "complete",
            "Database",
            "Words",
            "Supplier",
            "Registry",
            "cached_batch",
            "produce",
        ],
        "vocabulary/checkpoint.rs" => &[
            "Setting",
            "Database",
            "Supplier",
            "PredicateSlot",
            "FactsView",
            "CodeGraph",
            "Plan",
            "Checked",
            "Record",
            "Proof",
            "Group",
            "Snapshot",
        ],
        "vocabulary/derived/join.rs" => &[
            "PredicateBatch",
            "PredicateSlot",
            "FactsView",
            "complete",
            "produce",
            "Record",
            "Proof",
            "Layout",
            "Snapshot",
        ],
        "vocabulary/derived/structured.rs" => &[
            "Setting",
            "Database",
            "PredicateBatch",
            "PredicateSlot",
            "FactsView",
            "complete",
            "evaluate",
            "produce",
        ],
        "vocabulary/derived/persistence.rs" => &[
            "PredicateBatch",
            "cached_batch",
            "produce",
            "Record",
            "Proof",
            "Layout",
        ],
        "vocabulary/derived/yielding.rs" => &[
            "PredicateBatch",
            "PredicateSlot",
            "FactsView",
            "cached_batch",
            "get_or_compute",
            "lex",
            "parse",
            "reserve",
        ],
        "vocabulary/incremental/storage.rs" => &[
            "Setting",
            "Update",
            "Database",
            "Relation",
            "CodeGraph",
            "RowIndex",
            "Checked",
            "Plan",
            "Domain",
            "Reverse",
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
        for table in [INCREMENTAL, DERIVED] {
            let mut earlier = std::collections::BTreeSet::new();
            for &(name, deps) in table {
                for dep in deps {
                    assert!(earlier.contains(dep), "{name} -> {dep}");
                }
                assert!(earlier.insert(name));
            }
        }
    }
    #[test]
    fn join_planning_projection_and_storage_are_one_way() {
        for (unit, code) in [
            ("checkpoint", "use super::*;"),
            ("derived/join", "use super::Product as Cartesian;"),
            ("derived/join", "use super::persistence::Group as G;"),
            ("derived/persistence", "use super::yielding as project;"),
            ("derived/yielding", "use super::definition::reserve;"),
            ("derived/structured", "fn f(){crate::fast::complete();}"),
            ("derived/extra", ""),
            ("records/extra", ""),
            ("derived/join", "mod private { fn f(){} }"),
            ("derived/persistence", "use postcard::from_bytes as load;"),
            ("checkpoint", "use aperture_module_api::FactsView;"),
        ] {
            assert!(
                !check_source(&format!("vocabulary/{unit}"), code).is_empty(),
                "{unit} {code}"
            );
        }
        assert!(
            check_source(
                "vocabulary/derived/persistence",
                "use super::join::observe;"
            )
            .is_empty()
        );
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
    fn separates_assertion_projection_lowering_and_snapshot_access() {
        for (unit, allowed, forbidden) in [
            (
                "vocabulary/records",
                "use crate::{fast::ROWS, relation::Database};",
                "use aperture_model::PredicateBatch;",
            ),
            (
                "vocabulary/records/native",
                "use aperture_model::PredicateBatch;",
                "use super::Database as Db;",
            ),
            (
                "vocabulary/derived/yielding",
                "use super::super::records::Record;",
                "fn f(){resident::get_or_compute();}",
            ),
            (
                "syntax/bindings",
                "use super::Parser;",
                "use crate::vocabulary::Listed;",
            ),
            (
                "ask/temporal",
                "use crate::{fast, vocabulary::Listed};",
                "use crate::vocabulary::registry as r;",
            ),
            (
                "vocabulary/incremental/refresh",
                "fn f(){super::storage::restore();}",
                "use postcard::from_bytes as decode;",
            ),
            (
                "vocabulary/incremental/storage",
                "use postcard::from_bytes;",
                "use super::Domain as Index;",
            ),
        ] {
            assert!(check_source(unit, allowed).is_empty(), "{unit}: {allowed}");
            assert!(
                !check_source(unit, forbidden).is_empty(),
                "{unit}: {forbidden}"
            );
        }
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
            (
                "vocabulary/derived/yielding",
                "fn f(){crate::answer::near();}",
            ),
            ("vocabulary/records", "fn f(){crate::fast::complete();}"),
            (
                "vocabulary/derived/persistence",
                "use super::records::Proof;",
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
