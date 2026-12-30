//! Canonical local evidence for joins, direct edges and closure fingerprints.
use super::{Arc, Database, Error, Result, Serialize, Source, Val, digest, reads::Local};
#[derive(Serialize, PartialEq, Eq, PartialOrd, Ord, Clone)]
pub(super) enum ScalarKey {
    Int(i64),
    Real(u64),
    Text(Arc<str>),
    Unknown,
}
pub(super) fn scalar(db: &Database, i: u32, src: &Source) -> Result<Vec<(ScalarKey, bool)>> {
    let mut values = Vec::new();
    for (v, certain) in crate::fast::values(db, std::slice::from_ref(src), i)? {
        let key = match v {
            Val::Int(n) => ScalarKey::Int(n),
            Val::Real(r) => r
                .integer()
                .map_or_else(|| ScalarKey::Real(r.get().to_bits()), ScalarKey::Int),
            Val::Text(t) => ScalarKey::Text(t),
            Val::Unknown => ScalarKey::Unknown,
            Val::Id(_) => return Err(Error::invalid("expected a scalar comparison")),
        };
        values.push((key, certain));
    }
    values.sort_unstable();
    Ok(values)
}

pub(super) fn local(db: &Database, i: u32, reads: &[Local]) -> Result<Vec<u8>> {
    let mut values = Vec::with_capacity(reads.len());
    for read in reads {
        let mut result = 0;
        match read {
            Local::Exists(rel, back) => db.link(rel, *back)?.of(i, &mut |_, sure| {
                result = result.max(if sure { 2 } else { 1 })
            })?,
            Local::SelfLink(rel, back) => db.link(rel, *back)?.of(i, &mut |j, sure| {
                if i == j {
                    result = result.max(if sure { 2 } else { 1 })
                }
            })?,
            Local::Value(src) => {
                let data = scalar(db, i, src)?;
                values.extend_from_slice(&digest(&data)?.0);
                continue;
            }
            Local::Property(src, test) => {
                let r = db.get(&src.rel)?;
                let mut known = vec![None; r.columns().len()];
                let mut want = vec![false; known.len()];
                known[0] = Some(Val::Id(i));
                want[src.col] = true;
                r.rows(&known, &want, &mut |row, sure| {
                    result = result.max(match test.told(&row[src.col]) {
                        Some(false) => 0,
                        Some(true) if sure => 2,
                        _ => 1,
                    })
                })?;
            }
        }
        values.push(result);
    }
    Ok(values)
}
