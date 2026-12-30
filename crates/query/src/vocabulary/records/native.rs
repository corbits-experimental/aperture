//! Translate stable producer keys at the current snapshot boundary.
use super::{Arc, Error, PredicateSchema, Proof, Record, Result, Setting, Val, Value};
use aperture_model::PredicateBatch;

#[derive(Clone)]
pub(in crate::vocabulary) struct Backing(Arc<PredicateBatch>, usize);
impl Backing {
    pub(super) fn field(&self, name: &str) -> Val {
        let row = &self.0.rows[self.1];
        scalar(row.fields.get(name).unwrap_or(&row.value))
    }
}
fn scalar(v: &Value) -> Val {
    if let Some(i) = v.as_i64() {
        Val::Int(i)
    } else if let Some(n) = v.as_f64() {
        Val::real(n)
    } else if let Some(b) = v.as_bool() {
        Val::Int(b as i64)
    } else if let Some(s) = v.as_str() {
        Val::text(s)
    } else if v.is_null() {
        Val::Unknown
    } else {
        Val::text(&v.to_string())
    }
}

pub(in crate::vocabulary) fn records(
    s: &Setting,
    schema: &PredicateSchema,
    batch: &Arc<PredicateBatch>,
    resolve: impl Fn(&str, &str) -> Option<u32>,
) -> Result<Vec<Record>> {
    let scope: Arc<str> = batch.scope.as_str().into();
    let mut out = Vec::new();
    for (pos, a) in batch.rows.iter().enumerate() {
        if pos % 1024 == 0 {
            s.cx.progress.check()?;
        }
        let ends = schema
            .key
            .iter()
            .zip(&a.key)
            .map(|(kind, k)| {
                resolve(kind, k).ok_or_else(|| {
                    Error::invalid(format!("{}: unresolved {kind} `{k}`", schema.name))
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let id = schema.assertion_id(a);
        let proof = Arc::new(Proof {
            id: id.clone(),
            predicate: schema.name.clone(),
            scope: scope.clone(),
            certain: a.certain,
            evidence: a.evidence.clone(),
            parents: Default::default(),
            witnesses: Default::default(),
        });
        let mut row = Record {
            id,
            ends,
            values: Default::default(),
            native: Some(Backing(batch.clone(), pos)),
            certain: a.certain,
            proof,
        };
        if schema.symmetric && row.ends[0] != row.ends[1] {
            out.push(row.clone());
            row.ends.swap(0, 1);
            row.id.push_str(":reverse");
        }
        out.push(row);
    }
    Ok(out)
}
