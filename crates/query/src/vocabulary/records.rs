//! Project a checked assertion as one row identity and lazy column relations.
//! Binary verbs keep their adjacency paths. Queries asking only for a verb
//! never create assertion identities or evaluate auxiliary columns.
use super::{
    Facts, Listed, Setting,
    schema::{entity, kept},
};
use crate::{
    plan::{Set, Source},
    relation::{Database, Val},
    words::{Endpoint, Kind, Prop, Sort, Type, Words},
};
use aperture_model::{Error, FieldType, PredicateSchema, Result, Scalar};
use serde_json::{Value, json};
use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    sync::Arc,
};

pub(super) mod native;

#[derive(Clone)]
pub(super) struct Record {
    pub id: String,
    pub ends: Vec<u32>,
    pub native: Option<native::Backing>,
    pub values: BTreeMap<String, Val>,
    pub certain: bool,
    pub proof: Arc<Proof>,
}

/// Alternative complete bindings for the same key are disjunctive.
#[derive(serde::Serialize, PartialEq, Eq, Ord, PartialOrd)]
pub(super) struct Witness {
    pub certain: bool,
    pub bindings: BTreeMap<String, String>,
    pub inputs: Vec<String>,
}
/// Evidence is attached to a logical assertion. Derived steps refer to
/// their immediate inputs; shared ancestors are emitted only once.
pub(super) struct Proof {
    pub id: String,
    pub predicate: String,
    pub scope: Arc<str>,
    pub certain: bool,
    pub evidence: BTreeSet<String>,
    pub parents: BTreeMap<String, Arc<Proof>>,
    pub witnesses: BTreeSet<Witness>,
}
impl Proof {
    fn explain(&self) -> Value {
        let mut pending = vec![self];
        let mut steps = BTreeMap::new();
        while let Some(p) = pending.pop() {
            if steps.contains_key(&p.id) {
                continue;
            }
            steps.insert(
                &p.id,
                json!({
                    "predicate":p.predicate,"scope":&*p.scope,"certain":p.certain,
                    "evidence":p.evidence,"inputs":p.parents.keys().collect::<Vec<_>>(),
                    "witnesses":p.witnesses
                }),
            );
            pending.extend(p.parents.values().map(Arc::as_ref));
        }
        json!({"root":self.id,"steps":steps})
    }
}
pub(super) fn kind(word: &str) -> Type {
    kept(format!("assertion:{word}"))
}
pub(super) fn owns(word: &str, rel: &str) -> bool {
    rel.strip_prefix("assertion:")
        .is_some_and(|s| s.split(':').next() == Some(word))
}
pub(super) fn sort(t: Scalar) -> Sort {
    match t {
        Scalar::Integer | Scalar::Number => Sort::Number,
        Scalar::Boolean => Sort::YesNo,
        Scalar::Text => Sort::Text,
    }
}
#[derive(Clone, Copy)]
pub(super) enum Column {
    End(usize, Type),
    Reference(Type),
    Field(Sort),
}
#[derive(Clone)]
pub(super) struct Layout {
    pub word: Type,
    verb: Option<(usize, Type, usize, Type)>,
    pub columns: BTreeMap<Type, Column>,
}
impl Layout {
    pub fn new(word: &str) -> Self {
        let mut columns = BTreeMap::new();
        for (field, sort) in [
            ("assertion_id", Sort::Text),
            ("producer", Sort::Text),
            ("scope", Sort::Text),
            ("certain", Sort::YesNo),
            ("evidence", Sort::Json),
            ("evidence_count", Sort::Number),
            ("evidence_text", Sort::Text),
            ("provenance", Sort::Json),
        ] {
            columns.insert(field, Column::Field(sort));
        }
        Self {
            word: kept(word.into()),
            columns,
            verb: None,
        }
    }
    pub fn binary(&mut self) {
        if let (Some(Column::End(a, from)), Some(Column::End(b, to))) =
            (self.columns.get("source"), self.columns.get("target"))
        {
            self.verb = Some((*a, *from, *b, *to));
        }
    }
    pub fn add(&mut self, name: &str, col: Column) -> Result<()> {
        if self.columns.insert(kept(name.into()), col).is_some() {
            return Err(Error::invalid(format!(
                "{}: duplicate or reserved assertion field `{name}`",
                self.word
            )));
        }
        Ok(())
    }
    pub fn from_schema<'a>(
        word: &str,
        schema: &PredicateSchema,
        lookup: impl Fn(&str) -> Option<&'a str>,
    ) -> Result<Self> {
        let mut layout = Self::new(word);
        for (i, k) in schema.key.iter().enumerate() {
            let col = Column::End(i, entity(k)[0]);
            layout.add(schema.endpoint(i), col)?;
            if let Some(alias) = ["source", "target"].get(i)
                && *alias != schema.endpoint(i)
                && !schema.endpoints.iter().any(|x| x == alias)
            {
                layout.add(alias, col)?;
            }
        }
        if let Some(t) = schema.value {
            layout.add("value", Column::Field(sort(t)))?;
        }
        for (k, &t) in &schema.fields {
            layout.add(k, Column::Field(sort(t)))?;
        }
        for (k, t) in &schema.structured {
            let col = match t {
                FieldType::Scalar(x) => Column::Field(sort(*x)),
                FieldType::EntityRef(target) => Column::Reference(entity(target)[0]),
                FieldType::AssertionRef(target) => {
                    Column::Reference(kind(lookup(target).ok_or_else(|| {
                        Error::invalid(format!("{}: unknown predicate `{target}`", schema.name))
                    })?))
                }
                _ => Column::Field(Sort::Json),
            };
            layout.add(k, col)?;
        }
        Ok(layout)
    }
    fn rel(&self, name: &str) -> Type {
        kept(format!("{}:{name}", kind(self.word)))
    }
    pub fn words(&self, w: &mut Words) {
        let ty = kind(self.word);
        if let Some((_, a, _, b)) = self.verb {
            w.verbs.push(crate::words::Verb::new(
                self.word,
                entity(a),
                entity(b),
                self.rel("$pairs"),
            ));
        }
        w.kinds.push(Kind {
            word: self.word,
            gives: ty,
            set: Set::from(ty, vec![], 0),
        });
        for (&name, &column) in &self.columns {
            let rel = self.rel(name);
            let sort = match column {
                Column::Field(sort) => sort,
                Column::End(_, target) | Column::Reference(target) => {
                    w.endpoints.push(Endpoint {
                        word: name,
                        of: ty,
                        target,
                        rel,
                    });
                    Sort::Text
                }
            };
            w.props.push(Prop {
                word: name,
                of: entity(ty),
                sort,
                from: Source::new(rel, 1),
                old: None,
            });
        }
    }
    pub fn install<'a>(
        &self,
        s: &'a Setting<'a>,
        db: &mut Database<'a>,
        resolve: impl Fn(&str, Option<&str>) -> Result<Vec<(u32, bool)>> + 'a,
        make: impl Fn() -> Result<Vec<Record>> + 'a,
    ) {
        let ty = kind(self.word);
        let rows = Rc::new(OnceCell::<Arc<Vec<(u32, Record)>>>::new());
        let fetch = Rc::new(move || -> Result<Arc<Vec<(u32, Record)>>> {
            if let Some(hit) = rows.get() {
                return Ok(hit.clone());
            }
            let mut out = Vec::new();
            for (pos, r) in make()?.into_iter().enumerate() {
                if pos % 1024 == 0 {
                    s.cx.progress.check()?;
                }
                if pos >= s.cx.config.limits.size(&crate::fast::ROWS) {
                    return Err(Error::invalid("too many assertion rows; check query_rows"));
                }
                let label = format!("{} {}", r.proof.predicate, r.id);
                let id = s.make(ty, &r.id, &label, None);
                s.proofs.lock().unwrap().insert(id, r.proof.clone());
                out.push((id, r));
            }
            Ok(rows.get_or_init(|| Arc::new(out)).clone())
        });
        if let Some((a, _, b, _)) = self.verb {
            let pairs = fetch.clone();
            db.add(Listed::new(
                self.rel("$pairs"),
                &["source", "target"],
                move || {
                    let mut rows = BTreeMap::new();
                    for (_, r) in pairs()?.iter() {
                        *rows.entry((r.ends[a], r.ends[b])).or_insert(false) |= r.certain;
                    }
                    Ok(rows
                        .into_iter()
                        .map(|((a, b), sure)| (vec![Val::Id(a), Val::Id(b)], sure))
                        .collect())
                },
            ));
        }
        let resolve = Rc::new(resolve);
        let all = fetch.clone();
        db.add(Listed::new(ty, &["assertion"], move || {
            Ok(all()?
                .iter()
                .map(|(id, r)| (vec![Val::Id(*id)], r.certain))
                .collect())
        }));
        for (&name, &column) in &self.columns {
            let get = fetch.clone();
            // Proofs are graphs, often much larger than a scalar column.
            // Bound lookup lets the answer's limit take effect before encoding.
            if name == "provenance" {
                db.add(super::About::new(
                    self.rel(name),
                    &["assertion", "value"],
                    move |id| {
                        get()?;
                        if !s.made(id).is_some_and(|m| m.sort == ty) {
                            return Ok(vec![]);
                        }
                        let proof = s.proofs.lock().unwrap().get(&id).cloned();
                        Ok(proof
                            .into_iter()
                            .map(|p| (vec![Val::text(&p.explain().to_string())], true))
                            .collect())
                    },
                ));
                continue;
            }
            let resolve = resolve.clone();
            let relation = Listed::new(self.rel(name), &["assertion", "value"], move || {
                let rows = get()?;
                let mut out = Facts::with_capacity(rows.len());
                for (pos, (id, r)) in rows.iter().enumerate() {
                    if pos % 1024 == 0 {
                        s.cx.progress.check()?;
                    }
                    let v =
                        match column {
                            Column::End(i, _) => Val::Id(r.ends[i]),
                            Column::Field(_) => r.field(name),
                            Column::Reference(target) => {
                                let key = r.field(name);
                                let candidates = match key {
                                    Val::Text(ref k) => resolve(target, Some(k))?,
                                    // Unknown optional references admit any member of the
                                    // declared domain, never a certain negative join.
                                    Val::Unknown => resolve(target, None)?,
                                    _ => return Err(Error::invalid("invalid reference")),
                                };
                                if out.len().saturating_add(candidates.len())
                                    > s.cx.config.limits.size(&crate::fast::ROWS)
                                {
                                    return Err(Error::invalid(
                                        "reference candidates exceed query_rows",
                                    ));
                                }
                                out.extend(candidates.into_iter().map(|(end, certain)| {
                                    (vec![Val::Id(*id), Val::Id(end)], certain)
                                }));
                                continue;
                            }
                        };
                    out.push((vec![Val::Id(*id), v], true));
                }
                Ok(out)
            });
            db.add(
                if matches!(column, Column::End(..) | Column::Reference(_)) {
                    relation
                } else {
                    relation.open(1)
                },
            );
        }
    }
}
impl Record {
    fn field(&self, name: &str) -> Val {
        let p = &self.proof;
        match name {
            "assertion_id" => Val::text(&p.id),
            "scope" => Val::Text(p.scope.clone()),
            "producer" => Val::text(&p.predicate),
            "certain" => Val::Int(self.certain as i64),
            "evidence" => Val::text(&json!(p.evidence).to_string()),
            "evidence_text" => {
                Val::text(&p.evidence.iter().cloned().collect::<Vec<_>>().join("\n"))
            }
            "evidence_count" => Val::Int(p.evidence.len() as i64),
            _ if self.native.is_some() => self.native.as_ref().unwrap().field(name),
            _ => self.values.get(name).cloned().unwrap_or(Val::Unknown),
        }
    }
}
