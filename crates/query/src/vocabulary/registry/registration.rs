//! Validate and compose producer declarations, aliases and legacy adapters.
use super::{Origin, Projection, Registry};
use crate::vocabulary::{Supplier, declared, project, schema::available, words};
use crate::words::Words;
use aperture_model::{Error, PredicateSchema, Result, Scalar};
use aperture_module_api::{Analysis, Params, toml_value::Config};
use serde_json::{Map, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
/// A revision can omit both project plugins and embedder-supplied modules.
/// Keep independent definitions usable when some producers are unavailable.
/// The full project validates declarations against all loaded manifests.
pub fn restrict_to_loaded(
    mut all: Vec<Arc<dyn Supplier>>,
    analyses: &[Arc<dyn Analysis>],
    c: &mut Config,
    warnings: &mut Vec<String>,
) {
    let names: BTreeSet<_> = analyses
        .iter()
        .flat_map(|a| a.manifest().predicates)
        .map(|p| p.name)
        .collect();
    let mut loaded = |name: &str| {
        if name.is_empty() || names.contains(name) {
            return true;
        }
        warnings.push(format!("skipping alias for unavailable predicate `{name}`"));
        false
    };
    c.facts.retain(|f| loaded(&f.predicate));
    c.relations.retain(|r| loaded(&r.predicate));
    if c.derived.is_empty() || c.derived.len() > 32 {
        return;
    }
    let defs = std::mem::take(&mut c.derived);
    if extend(&mut all, analyses, c).is_err() {
        c.derived = defs;
        return; // Regular validation reports the configuration error.
    }
    for d in defs {
        match crate::vocabulary::derived::extend(&mut all, std::slice::from_ref(&d), &c.limits) {
            Ok(()) => c.derived.push(d),
            Err(e) => warnings.push(format!(
                "skipping definition while plugins are unavailable: {e}"
            )),
        }
    }
}

/// Build once for validation or on demand for a query. Only loaded, trusted
/// producers participate. Merely discovering schemas never runs an analysis.
pub fn extend(
    all: &mut Vec<Arc<dyn Supplier>>,
    analyses: &[Arc<dyn Analysis>],
    c: &Config,
) -> Result<()> {
    let mut w = words(all);
    let mut reg = Registry::default();
    let mut by_name = BTreeMap::new();
    for a in analyses {
        let m = a.manifest();
        for schema in &m.predicates {
            schema.validate()?;
            if a.describe_scope(&schema.name) {
                reg.scopes.insert(schema.name.clone());
            }
            if let Some(filter) = a.import_filter(&schema.name) {
                reg.filters.insert(schema.name.clone(), filter);
            }
            if by_name
                .insert(
                    schema.name.clone(),
                    (schema.clone(), m.clone(), a.snapshot_safe(&schema.name)),
                )
                .is_some()
            {
                return Err(Error::invalid(format!(
                    "duplicate predicate `{}`",
                    schema.name
                )));
            }
            for k in schema.key.iter().filter(|k| k.starts_with("entity:")) {
                if reg.entities.insert(k.clone()) {
                    available(&w, &k["entity:".len()..])?;
                }
            }
            reg.projections.push(Projection {
                origin: Origin::Native(a.snapshot_safe(&schema.name)),
                word: schema.word.clone(),
                schema: schema.clone(),
                params: Map::new(),
                default: None,
            });
        }
    }
    let mut alias = |name: &str,
                     word: &str,
                     property: bool,
                     params: &Map<String, Value>,
                     default: Option<Value>|
     -> Result<()> {
        let Some((schema, m, safe)) = by_name.get(name) else {
            return Err(Error::invalid(format!("unknown predicate `{name}`")));
        };
        if schema.value.is_some() != property
            || default
                .as_ref()
                .is_some_and(|v| !schema.value.is_some_and(|t| t.accepts(v)))
        {
            return Err(Error::invalid(format!("`{word}` does not match `{name}`")));
        }
        Params::build(m, params)?;
        reg.projections.push(Projection {
            origin: Origin::Native(*safe),
            word: word.into(),
            schema: schema.clone(),
            params: params.clone(),
            default,
        });
        Ok(())
    };
    for f in &c.facts {
        if !f.predicate.is_empty() {
            if !f.analysis.is_empty()
                || !f.field.is_empty()
                || !f.of.is_empty()
                || !f.sort.is_empty()
            {
                return Err(Error::invalid(
                    "a predicate supplies its own type and producer",
                ));
            }
            alias(&f.predicate, &f.word, true, &f.params, f.otherwise.clone())?;
        } else if f.analysis.is_empty() {
            return Err(Error::invalid("[[fact]] needs an analysis or predicate"));
        }
    }
    for r in &c.relations {
        if !r.predicate.is_empty() {
            if [&r.analysis, &r.from, &r.to, &r.source, &r.target]
                .iter()
                .any(|x| !x.is_empty())
            {
                return Err(Error::invalid(
                    "a predicate supplies its own endpoints and producer",
                ));
            }
            alias(&r.predicate, &r.word, false, &r.params, None)?;
        }
    }
    let mut used = BTreeSet::new();
    for p in &reg.projections {
        available(&w, &p.word)?;
        reg.layouts.insert(
            p.word.clone(),
            super::Layout::from_schema(&p.word, &p.schema, |name| {
                by_name.get(name).map(|(schema, _, _)| schema.word.as_str())
            })?,
        );
        if !used.insert(&p.word) || reg.entities.contains(&format!("entity:{}", p.word)) {
            return Err(Error::invalid(format!(
                "duplicate predicate word `{}`",
                p.word
            )));
        }
    }
    w.add(reg.words());
    legacy(&mut reg, c, &w)?;
    all.push(Arc::new(reg));
    crate::vocabulary::derived::extend(all, &c.derived, &c.limits)
}

fn legacy(reg: &mut Registry, c: &Config, w: &Words) -> Result<()> {
    let facts: Vec<_> = c
        .facts
        .iter()
        .filter(|f| f.predicate.is_empty())
        .cloned()
        .collect();
    declared::check(&facts, w)?;
    project::check(c, w)?;
    for f in facts {
        let sort = if f.sort == "text" {
            Scalar::Text
        } else {
            Scalar::Integer
        };
        let schema = PredicateSchema::new(
            &format!("ranking.{}.{}", f.of, f.word),
            &f.word,
            &[&f.of],
            Some(sort),
        );
        reg.projections.push(Projection {
            schema,
            word: f.word.clone(),
            params: Map::new(),
            default: None,
            origin: Origin::Ranking(f),
        });
    }
    for r in c.relations.iter().filter(|r| r.predicate.is_empty()) {
        let schema = PredicateSchema::new(
            &format!("table.{}", r.word),
            &r.word,
            &[&r.from, &r.to],
            None,
        );
        reg.projections.push(Projection {
            schema,
            word: r.word.clone(),
            params: Map::new(),
            default: None,
            origin: Origin::Table(r.clone()),
        });
    }
    Ok(())
}
