//! Bound and unbound access to a Cartesian product.
use super::{OnceLock, Relation, Setting, Take, Val, entities};
use aperture_model::{Error, Result};
// A complete Cartesian product is already represented by its two domains.
// Resolve either bound endpoint by binary search; never store all N*M pairs.
pub(super) struct Product<'a> {
    pub(super) setting: &'a Setting<'a>,
    pub(super) name: &'static str,
    pub(super) kinds: [String; 2],
    pub(super) domains: OnceLock<[Vec<u32>; 2]>,
}
impl Relation for Product<'_> {
    fn name(&self) -> &str {
        self.name
    }
    fn columns(&self) -> &[&'static str] {
        &["source", "value"]
    }
    fn cost(&self, known: &[bool]) -> Option<f64> {
        Some(
            known
                .iter()
                .enumerate()
                .filter(|(_, bound)| !**bound)
                .map(|(i, _)| {
                    self.domains
                        .get()
                        .map_or(self.setting.graph.len(), |domains| domains[i].len())
                        as f64
                })
                .product(),
        )
    }
    fn rows(&self, known: &[Option<Val>], _: &[bool], take: Take) -> Result<()> {
        let s = self.setting;
        s.cx.progress.check()?;
        let domains = self.domains.get_or_init(|| {
            let domains = self.kinds.each_ref().map(|k| {
                let mut ids = entities::domain(s, k);
                ids.sort_unstable();
                ids
            });
            if s.cx.params.bool("explain") {
                s.note(format!(
                    "{}: Cartesian product of {} × {} entities, 0 shards read",
                    self.name,
                    domains[0].len(),
                    domains[1].len()
                ));
            }
            domains
        });
        let limit = s.cx.config.limits.size(&crate::fast::ROWS);
        if domains[0].len().saturating_mul(domains[1].len().max(1)) > limit {
            return Err(Error::invalid(format!(
                "more than {limit} derived rows; check query_rows"
            )));
        }
        let select = |i: usize| -> &[u32] {
            let ids = &domains[i];
            match known[i].as_ref() {
                None => ids,
                Some(Val::Id(id)) => ids.binary_search(id).map_or(&[], |j| &ids[j..=j]),
                _ => &[],
            }
        };
        let targets = select(1);
        for &a in select(0) {
            for (pos, &b) in targets.iter().enumerate() {
                if pos % 1024 == 0 {
                    s.cx.progress.check()?;
                }
                take(&[Val::Id(a), Val::Id(b)], true);
            }
        }
        Ok(())
    }
}
