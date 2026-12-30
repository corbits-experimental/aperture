//! Producer schemas and query projections share the same registry. Execution
//! stays behind the existing Relation interface, including graph fast paths.
use super::entities::{accepts, domain};
use super::records::{self, Layout};
use super::schema::{add_word, entity, kept};
use super::{Facts, Linked, Listed, Setting, Supplier, declared, project, yes};
use crate::plan::{Set, Source};
use crate::relation::{Database, Val};
use crate::words::Words;
use crate::words::{Kind, Prop, Sort};
use aperture_model::{Error, NodeId, PredicateBatch, PredicateSchema, Result, Scalar};
use aperture_module_api::ImportFilter;
use aperture_module_api::toml_value::{Fact, ProjectRelation};
use rustc_hash::FxHashMap;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::{rc::Rc, sync::Arc};

#[derive(Clone)]
enum Origin {
    Native(bool),
    Ranking(Fact),
    Table(ProjectRelation),
}

#[derive(Clone)]
struct Projection {
    origin: Origin,
    pub schema: PredicateSchema,
    pub word: String,
    pub params: Map<String, Value>,
    pub default: Option<Value>,
}

fn scalar(v: &Value) -> Val {
    if let Some(n) = v.as_i64() {
        Val::Int(n)
    } else if let Some(b) = v.as_bool() {
        yes(b)
    } else if let Some(t) = v.as_str() {
        Val::text(t)
    } else {
        Val::Unknown
    }
}

fn resolve(s: &Setting, kind: &str, key: &str) -> Option<u32> {
    if kind == "file" {
        return s.around.file(key);
    }
    if kind.starts_with("entity:") {
        return Some(s.make(entity(kind)[0], key, key, None));
    }
    let i = s.graph.idx(NodeId::from_hex(key)?)? as u32;
    accepts(kind, &s.node(i)?).then_some(i)
}

/// Reference targets are resolved lazily, so inspecting an unrelated field
/// never executes another producer. Only the target's default projection is
/// authoritative; aliases may intentionally select a different coverage.
fn reference<'a>(
    s: &'a Setting<'a>,
    registry: Rc<Registry>,
) -> impl Fn(&str, Option<&str>) -> Result<Vec<(u32, bool)>> + 'a {
    let indexes = std::cell::RefCell::new(BTreeMap::<String, BTreeMap<String, (u32, bool)>>::new());
    move |kind, key| {
        let missing = || {
            Error::invalid(format!(
                "unresolved {kind} reference `{}`",
                key.unwrap_or_default()
            ))
        };
        let Some(word) = kind.strip_prefix("assertion:") else {
            if let Some(k) = key {
                return Ok(vec![(resolve(s, kind, k).ok_or_else(missing)?, true)]);
            }
            let ids = if kind.starts_with("entity:") {
                registry.instances(s, kind)?
            } else {
                domain(s, kind)
            };
            return Ok(ids.into_iter().map(|i| (i, false)).collect());
        };
        let p = registry
            .projections
            .iter()
            .find(|p| p.word == word)
            .ok_or_else(missing)?;
        let mut known = indexes.borrow_mut();
        if !known.contains_key(word) {
            let batch = p.batch(s, &registry)?;
            let mut ids = BTreeMap::new();
            let scope: Arc<str> = batch.scope.as_str().into();
            for (i, row) in batch.rows.iter().enumerate() {
                if i % 1024 == 0 {
                    s.cx.progress.check()?;
                }
                let id = p.schema.assertion_id(row);
                let local = s.make(
                    records::kind(word),
                    &id,
                    &format!("{} {id}", p.schema.name),
                    None,
                );
                s.proofs.lock().unwrap().entry(local).or_insert_with(|| {
                    Arc::new(records::Proof {
                        id: id.clone(),
                        predicate: p.schema.name.clone(),
                        scope: scope.clone(),
                        certain: row.certain,
                        evidence: row.evidence.clone(),
                        parents: Default::default(),
                        witnesses: Default::default(),
                    })
                });
                ids.insert(id, (local, row.certain));
            }
            known.insert(word.into(), ids);
        }
        match key {
            Some(k) => Ok(vec![*known[word].get(k).ok_or_else(missing)?]),
            None => Ok(known[word].values().map(|(i, _)| (*i, false)).collect()),
        }
    }
}
impl Projection {
    fn relation(&self) -> &'static str {
        kept(format!("predicate {} {}", self.word, self.schema.key[0]))
    }
    fn batch(&self, s: &Setting, registry: &Registry) -> Result<Arc<PredicateBatch>> {
        let b = s.cx.predicate(&self.schema.name, &self.params, s.old)?;
        // Enumerating a custom kind also consumes every contributing batch.
        // A malformed neighboring endpoint must not create a phantom entity.
        if self.schema.key.iter().any(|k| k.starts_with("entity:")) {
            for (i, row) in b.rows.iter().enumerate() {
                if i % 1024 == 0 {
                    s.cx.progress.check()?;
                }
                for (kind, key) in self.schema.key.iter().zip(&row.key) {
                    if !kind.starts_with("entity:") && resolve(s, kind, key).is_none() {
                        return Err(Error::invalid(format!(
                            "{} row {}: unresolved {kind} `{key}`",
                            self.schema.name,
                            i + 1
                        )));
                    }
                }
            }
        }
        if b.reused && s.cx.params.bool("explain") {
            s.note(format!("{}: reused producer batch", self.schema.name));
        }
        if s.cx.params.bool("explain") || registry.scopes.contains(&self.schema.name) {
            s.note(format!(
                "{}: {} ({} keys, {})",
                self.word,
                self.schema.name,
                b.rows.len(),
                b.scope
            ));
        }
        Ok(b)
    }
    fn links(&self, s: &Setting, registry: &Registry) -> Result<crate::net::Draft> {
        let batch = self.batch(s, registry)?;
        let mut links = Vec::with_capacity(batch.rows.len());
        for (i, row) in batch.rows.iter().enumerate() {
            if i % 1024 == 0 {
                s.cx.progress.check()?;
            }
            let at = |j: usize| {
                resolve(s, &self.schema.key[j], &row.key[j]).ok_or_else(|| {
                    Error::invalid(format!(
                        "{} row {}: unresolved {} `{}`",
                        self.schema.name,
                        i + 1,
                        self.schema.key[j],
                        row.key[j]
                    ))
                })
            };
            let (a, b) = (at(0)?, at(1)?);
            links.push((a, b, row.certain));
            if self.schema.symmetric && a != b {
                links.push((b, a, row.certain));
            }
        }
        Ok(crate::net::Draft::guessed(links))
    }
    fn facts(&self, s: &Setting, registry: &Registry) -> Result<Facts> {
        match &self.origin {
            Origin::Ranking(f) => return declared::facts(s, f),
            Origin::Table(r) => return project::pairs(s, r),
            Origin::Native(_) => {}
        }
        let batch = self.batch(s, registry)?;
        let schema = &self.schema;
        let mut out = vec![];
        let mut known = FxHashMap::default();
        for (i, row) in batch.rows.iter().enumerate() {
            if i % 1024 == 0 {
                s.cx.progress.check()?;
            }
            let a = resolve(s, &schema.key[0], &row.key[0]).ok_or_else(|| {
                Error::invalid(format!(
                    "{} row {}: unresolved {} `{}`",
                    schema.name,
                    i + 1,
                    schema.key[0],
                    row.key[0]
                ))
            })?;
            // A tentative value cannot prove the negation of any other value.
            known.insert(
                a,
                if row.certain {
                    scalar(&row.value)
                } else {
                    Val::Unknown
                },
            );
        }
        {
            let kind = &schema.key[0];
            let ids = if kind.starts_with("entity:") {
                registry.instances(s, kind)?
            } else {
                domain(s, kind)
            };
            let missing = self.default.as_ref().map(scalar).unwrap_or(Val::Unknown);
            out.extend(ids.into_iter().map(|i| {
                (
                    vec![
                        Val::Id(i),
                        known.remove(&i).unwrap_or_else(|| missing.clone()),
                    ],
                    true,
                )
            }));
        }
        Ok(out)
    }
}

#[derive(Clone, Default)]
struct Registry {
    filters: BTreeMap<String, ImportFilter>,
    scopes: BTreeSet<String>,
    layouts: BTreeMap<String, Layout>,
    projections: Vec<Projection>,
    entities: BTreeSet<String>,
}
impl Registry {
    fn instances(&self, s: &Setting, kind: &str) -> Result<Vec<u32>> {
        let mut ids = BTreeSet::new();
        for p in &self.projections {
            for (i, k) in p.schema.key.iter().enumerate().filter(|(_, k)| *k == kind) {
                for row in &p.batch(s, self)?.rows {
                    ids.insert(s.make(entity(k)[0], &row.key[i], &row.key[i], None));
                }
            }
        }
        Ok(ids.into_iter().collect())
    }
}

impl Supplier for Registry {
    fn import_filter(&self, rel: &str) -> Option<ImportFilter> {
        let p = self.projections.iter().find(|p| p.relation() == rel)?;
        self.filters.get(&p.schema.name).copied()
    }
    fn current_only(&self, rel: &str) -> Option<String> {
        if let Some(path) = rel.strip_prefix("assertion:")
            && let Some((word, field)) = path.split_once(':')
            && let Some(p) = self.projections.iter().find(|p| p.word == word)
            && let Some(aperture_model::FieldType::AssertionRef(name)) =
                p.schema.structured.get(field)
            && self
                .projections
                .iter()
                .any(|t| t.schema.name == *name && matches!(t.origin, Origin::Native(false)))
        {
            return Some(format!("`{name}` requires the current project"));
        }
        self.projections.iter().find_map(|p| {
            if !records::owns(&p.word, rel)
                && p.relation() != rel
                && !p
                    .schema
                    .key
                    .iter()
                    .any(|k| k.starts_with("entity:") && k == rel)
            {
                return None;
            }
            Some(match &p.origin {
                Origin::Native(true) => return None,
                Origin::Native(false) => {
                    format!("`{}` requires the current project", p.schema.name)
                }
                Origin::Ranking(f) => format!(
                    "[[fact]] {}: it is known only for the project as it is now",
                    f.word
                ),
                Origin::Table(r) => format!(
                    "[[relation]] {}: it is known only for the project as it is now",
                    r.word
                ),
            })
        })
    }
    fn reproducible(&self, rel: &str) -> bool {
        self.projections.iter().any(|p| {
            // Current-only producers must run or revalidate their input contract
            // before dependency comparison. Only graph-local inputs can skip it.
            matches!(p.origin, Origin::Native(_))
                && p.relation() == rel
                && p.schema
                    .key
                    .iter()
                    .all(|k| matches!(k.as_str(), "file" | "type" | "function"))
        })
    }
    fn words(&self) -> Words {
        let mut w = Words::default();
        for p in &self.projections {
            if let Some(l) = self.layouts.get(&p.word) {
                l.words(&mut w);
            }
            if p.schema.key.len() == 2 || p.schema.value.is_some() {
                add_word(&mut w, &p.schema, &p.word, p.relation());
            }
            if matches!(p.origin, Origin::Ranking(_)) && p.schema.value == Some(Scalar::Text) {
                // Preserve suggestions for unknown choices in legacy rankings.
                if let Some(prop) = w.props.last_mut() {
                    prop.sort = Sort::Choice;
                }
            }
        }
        for k in &self.entities {
            let word = kept(k["entity:".len()..].into());
            let rel = kept(k.clone());
            w.kinds.push(Kind {
                word,
                gives: rel,
                set: Set::from(rel, vec![], 0),
            });
            w.props.push(Prop {
                word: "name",
                of: entity(k),
                sort: Sort::Text,
                from: Source::new(rel, 1),
                old: None,
            });
        }
        w
    }
    fn relations<'a>(&self, s: &'a Setting<'a>, db: &mut Database<'a>) {
        let registry = Rc::new(self.clone());
        for p in &self.projections {
            if let Some(layout) = self.layouts.get(&p.word) {
                let (p, reg) = (p.clone(), registry.clone());
                let only = p.schema.key.len() != 2 && p.schema.value.is_none();
                layout.install(s, db, reference(s, reg.clone()), move || {
                    let batch = p.batch(s, &reg)?;
                    records::native::records(s, &p.schema, &batch, |kind, k| resolve(s, kind, k))
                });
                if only {
                    continue;
                }
            }
            let (p, reg) = (p.clone(), registry.clone());
            if p.schema.value.is_none() && matches!(p.origin, Origin::Native(_)) {
                db.add(Linked::new(p.relation(), ["source", "target"], move || {
                    p.links(s, &reg)
                }));
                continue;
            }
            let scalar = p.schema.value.is_some();
            let r =
                Listed::new(p.relation(), &["source", "value"], move || p.facts(s, &reg)).shared(s);
            db.add(if scalar { r.open(1) } else { r });
        }
        for k in &self.entities {
            let (k, reg) = (kept(k.clone()), registry.clone());
            db.add(Listed::new(k, &["entity", "name"], move || {
                Ok(reg
                    .instances(s, k)?
                    .into_iter()
                    .map(|i| (vec![Val::Id(i), Val::text(&s.made(i).unwrap().label)], true))
                    .collect())
            }));
        }
    }
}

mod registration;
pub use registration::{extend, restrict_to_loaded};
