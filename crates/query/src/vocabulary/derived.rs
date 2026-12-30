//! A definition sees only predicates already in scope. This makes recursive
//! calls impossible, including through negation and count.
use super::{
    Facts, IndexRows, Listed, Rows, Setting, Shown, Supplier, entities, incremental, schema, words,
};
use crate::check::Checked;
use crate::world::named;
use crate::{
    relation::{Database, Relation, Take, Val},
    words::Words,
};
use aperture_model::{Error, PredicateSchema, Result};
use std::sync::{Arc, Mutex, OnceLock};
mod definition;
mod join;
mod persistence;
mod product;
mod resident;
mod structured;
mod yielding;
pub use definition::{extend, inline};
use product::Product;
use std::collections::BTreeMap;

/// The current vocabulary ABI uses static strings. Bound the amount of
/// permanent storage a long-running server can allocate for ad hoc names.
fn reserve(word: &str) -> Result<()> {
    static NAMES: Mutex<std::collections::BTreeSet<String>> =
        Mutex::new(std::collections::BTreeSet::new());
    let mut names = NAMES.lock().unwrap();
    if word.len() > 128 || (names.len() >= 16384 && !names.contains(word)) {
        return Err(Error::invalid(
            "derived word exceeds the vocabulary budget (128 bytes per name, 16384 distinct names)",
        ));
    }
    names.insert(word.into());
    Ok(())
}

#[derive(Clone)]
struct Derived {
    schema: PredicateSchema,
    source: String,
    inputs: Vec<Arc<dyn Supplier>>,
    count: bool,
    product: bool,
    reusable: bool,
    current_only: Option<String>,
}

impl Derived {
    fn indexed(&self, s: &Setting) -> Result<IndexRows> {
        let mut w = words(&self.inputs);
        w.limits = s.cx.config.limits.clone();
        let q = crate::compile::read(&self.source, &w, s.now)?;
        let make = || self.evaluate(s, &q);
        if self.current_only.is_some()
            || !q.named.is_empty()
            || !s.materialize()
            || !incremental::graph_only(&q.plan, &self.inputs)
        {
            return make();
        }
        let key = aperture_model::BlobId::of(
            format!(
                "{:?}:{:?}:{}:{}:{}",
                self.schema, q.plan, self.count, s.by_name, s.old
            )
            .as_bytes(),
        );
        resident::get_or_compute(s, key, &self.schema.name, make)
    }
    fn relation(&self) -> &'static str {
        schema::kept(self.schema.name.clone())
    }
    fn evaluate(&self, s: &Setting, query: &Checked) -> Result<IndexRows> {
        let mut world = Shown {
            setting: s,
            db: s.database(&self.inputs),
            renamed: None,
        };
        if let Some(p) = named(query, &world)?.first() {
            return Err(Error::invalid(p.say.clone()));
        }
        if let Some(rows) = incremental::project(
            s,
            query,
            &mut world.db,
            &self.schema,
            self.count,
            &self.inputs,
        )? {
            return Ok(rows);
        }
        self.project(s, query, &world.db)
            .map(|rows| Arc::new(Rows::new(rows, 2)) as IndexRows)
    }
    fn project(&self, s: &Setting, query: &Checked, db: &Database) -> Result<Facts> {
        let rows = crate::fast::complete(&query.plan, db)?.rows;
        if self.schema.value.is_none() {
            return Ok(rows
                .into_iter()
                .map(|(ids, certain)| (ids.into_iter().map(Val::Id).collect(), certain))
                .collect());
        }
        let mut groups = BTreeMap::<u32, BTreeMap<u32, bool>>::new();
        for (ids, sure) in rows {
            let target = if self.count { ids[1] } else { ids[0] };
            *groups.entry(ids[0]).or_default().entry(target).or_default() |= sure;
        }
        Ok(entities::domain(s, &self.schema.key[0])
            .into_iter()
            .map(|i| {
                let v = match groups.get(&i) {
                    Some(g) if !g.values().all(|v| *v) => Val::Unknown,
                    Some(g) => Val::Int(g.len() as i64),
                    None => Val::Int(0),
                };
                (vec![Val::Id(i), v], true)
            })
            .collect())
    }
}
impl Supplier for Derived {
    fn current_only(&self, rel: &str) -> Option<String> {
        if self.relation() == rel {
            self.current_only.clone()
        } else {
            None
        }
    }
    fn reproducible(&self, rel: &str) -> bool {
        self.reusable && self.relation() == rel
    }
    fn words(&self) -> Words {
        let mut w = Words::default();
        schema::add_word(&mut w, &self.schema, &self.schema.word, self.relation());
        w
    }
    fn relations<'a>(&self, s: &'a Setting<'a>, db: &mut Database<'a>) {
        if self.product && s.materialize() {
            db.add(Product {
                setting: s,
                name: self.relation(),
                kinds: [self.schema.key[0].clone(), self.schema.key[1].clone()],
                domains: OnceLock::new(),
            });
            return;
        }
        let d = self.clone();
        let r =
            Listed::prepared(self.relation(), &["source", "value"], move || d.indexed(s)).shared(s);
        db.add(if self.schema.value.is_some() {
            r.open(1)
        } else {
            r
        });
    }
}
