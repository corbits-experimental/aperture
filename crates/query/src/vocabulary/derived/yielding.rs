//! Checked projection from arbitrary joins to a keyed, reusable relation.
use super::{
    Arc, Checked, Database, Error, Result, Setting, Shown, Supplier, Val, Words, named, words,
};
use crate::{
    check::Col,
    vocabulary::records::{self, Layout, Proof, Record},
    world::World,
};
use std::collections::BTreeMap;

#[derive(Clone)]
pub(super) struct Yielding {
    pub(super) layout: Layout,
    pub(super) source: String,
    pub(super) names: Vec<String>,
    pub(super) inputs: Vec<Arc<dyn Supplier>>,
    pub(super) current: Option<String>,
}
impl Yielding {
    fn evaluate(&self, s: &Setting) -> Result<Vec<Record>> {
        let mut w = words(&self.inputs);
        w.limits = s.cx.config.limits.clone();
        let q = crate::compile::read(&self.source, &w, s.now)?;
        let mut world = Shown {
            setting: s,
            db: s.database(&self.inputs),
            renamed: None,
        };
        if let Some(e) = named(&q, &world)?.first() {
            return Err(Error::invalid(e.say.clone()));
        }
        let cached = if self.current.is_none() {
            super::persistence::bindings(s, &mut world.db, &q, &self.inputs, self.layout.word)?
        } else {
            None
        };
        let rows = match cached {
            Some(rows) => rows,
            None => crate::fast::complete(&q.plan, &world.db)?.rows,
        };
        self.project(s, &world, &q, rows)
    }
    fn project(
        &self,
        s: &Setting,
        world: &Shown,
        q: &Checked,
        rows: Vec<(Vec<u32>, bool)>,
    ) -> Result<Vec<Record>> {
        let db = &world.db;
        let mut out = BTreeMap::<String, Record>::new();
        let cols = &q.show[q.show.len() - self.names.len()..];
        let predicate = format!("derived.{}", self.layout.word);
        let scope: Arc<str> = self.source.clone().into();
        for (pos, (ids, certain)) in rows.into_iter().enumerate() {
            if pos % 1024 == 0 {
                s.cx.progress.check()?;
            }
            let mut visited = Vec::new();
            let mut near = |of: usize, via: &[crate::plan::Source]| {
                crate::fast::navigate(db, ids[of], via, |i| visited.push(i))
            };
            let mut ends = vec![];
            let mut values = BTreeMap::new();
            for (name, (_, col)) in self.names.iter().zip(cols) {
                match col {
                    Col::Thing(i) => ends.push(ids[*i]),
                    Col::Near { of, via } => ends.push(
                        near(*of, via)?.ok_or_else(|| Error::invalid("missing derived key"))?,
                    ),
                    Col::Prop { of, via, from, .. } => {
                        let value = match near(*of, via)? {
                            None => Val::Unknown,
                            Some(i) => match crate::fast::values(db, from, i)?.as_slice() {
                                [] => Val::Unknown,
                                [(v, true)] => v.clone(),
                                [(_, false)] => Val::Unknown,
                                _ => {
                                    return Err(Error::invalid(format!(
                                        "{}: multiple values for `{name}`",
                                        self.layout.word
                                    )));
                                }
                            },
                        };
                        values.insert(name.clone(), value);
                    }
                    _ => unreachable!(),
                }
            }
            let keys = ends.iter().map(|i| world.thing(*i).key).collect::<Vec<_>>();
            let id = format!(
                "{predicate}@1:{:016x}",
                aperture_model::stable_hash(&serde_json::to_vec(&keys).unwrap())
            );
            let mut parents = BTreeMap::new();
            {
                let proofs = s.proofs.lock().unwrap();
                for i in ids.iter().chain(&visited) {
                    if let Some(p) = proofs.get(i) {
                        parents.insert(p.id.clone(), p.clone());
                    }
                }
            }
            let bindings = q
                .items
                .iter()
                .zip(&ids)
                .map(|((name, _), id)| (name.clone(), world.thing(*id).key))
                .collect();
            let witness = records::Witness {
                certain,
                bindings,
                inputs: parents.keys().cloned().collect(),
            };
            if let Some(old) = out.get_mut(&id) {
                if old.ends != ends || old.values != values {
                    return Err(Error::invalid(format!(
                        "conflicting rows for {predicate}; yield another endpoint to disambiguate"
                    )));
                }
                old.certain |= certain;
                // Nothing is published until the projection has succeeded.
                let proof = Arc::get_mut(&mut old.proof).expect("unpublished projection");
                proof.certain = old.certain;
                proof.witnesses.insert(witness);
                for (key, p) in parents {
                    if !proof.parents.contains_key(&key) {
                        proof.evidence.extend(p.evidence.iter().cloned());
                        proof.parents.insert(key, p);
                    }
                }
                continue;
            }
            let proof = Arc::new(Proof {
                id: id.clone(),
                predicate: predicate.clone(),
                scope: scope.clone(),
                certain,
                witnesses: [witness].into(),
                evidence: parents
                    .values()
                    .flat_map(|p| p.evidence.iter().cloned())
                    .collect(),
                parents,
            });
            out.insert(
                id.clone(),
                Record {
                    id,
                    ends,
                    native: None,
                    values,
                    certain,
                    proof,
                },
            );
        }
        Ok(out.into_values().collect())
    }
}
impl Supplier for Yielding {
    fn current_only(&self, rel: &str) -> Option<String> {
        records::owns(self.layout.word, rel)
            .then(|| self.current.clone())
            .flatten()
    }
    fn words(&self) -> Words {
        let mut w = Words::default();
        self.layout.words(&mut w);
        w
    }
    fn relations<'a>(&self, s: &'a Setting<'a>, db: &mut Database<'a>) {
        let d = self.clone();
        self.layout
            .install(s, db, |_, _| unreachable!(), move || d.evaluate(s));
    }
}
