//! Snapshot-local row lookup and dense indexes over stable partitions.
use super::{
    Arc, CodeGraph, Error, Group, IndexRows, OnceLock, Result, RowIndex, Rows, Setting, Take, Val,
    partitions::Partitions,
};
impl Partitions {
    pub(super) fn index(self, scalar: bool) -> IndexRows {
        let owners = self.len();
        Arc::new(Snapshot {
            owners,
            len: if scalar { owners } else { self.matched() },
            scalars: OnceLock::new(),
            groups: self,
            scalar,
            all: OnceLock::new(),
        })
    }
}
// Query-local dense scalar index for scans followed by many lookups (e.g.
// filtering on a count and displaying it). The configured row limit is at
// most 1 billion, leaving two reserved values for missing and unknown.
const MISSING: u32 = u32::MAX;
const UNKNOWN: u32 = MISSING - 1;
struct Scalars(Vec<u32>);
impl Scalars {
    fn build(s: &Setting, groups: &Partitions) -> Result<Self> {
        let mut data = vec![MISSING; s.graph.len()];
        for (pos, (&key, group)) in groups.iter().enumerate() {
            if pos % 1024 == 0 {
                s.cx.progress.check()?;
            }
            let i = s
                .graph
                .idx(key)
                .ok_or_else(|| Error::invalid("missing derived owner"))?;
            data[i] = if group.unknown {
                UNKNOWN
            } else {
                group.count as u32
            };
        }
        Ok(Self(data))
    }
    fn read(&self, known: &[Option<Val>], take: Take) {
        let mut emit = |i: u32, n: u32| {
            if n == MISSING {
                return;
            }
            let v = if n == UNKNOWN {
                Val::Unknown
            } else {
                Val::Int(n as i64)
            };
            if known[1].as_ref().is_none_or(|want| *want == v) {
                take(&[Val::Id(i), v], true);
            }
        };
        match &known[0] {
            Some(Val::Id(i)) => {
                if let Some(&n) = self.0.get(*i as usize) {
                    emit(*i, n);
                }
            }
            None => {
                for (i, &n) in self.0.iter().enumerate() {
                    emit(i as u32, n);
                }
            }
            _ => {}
        }
    }
}
struct Snapshot {
    len: usize,
    owners: usize,
    scalars: OnceLock<Scalars>,
    groups: Partitions,
    scalar: bool,
    all: OnceLock<Rows>,
}
impl Snapshot {
    fn emit(&self, g: &CodeGraph, i: u32, group: &Group, take: Take) -> Result<()> {
        if self.scalar {
            let value = if group.unknown {
                Val::Unknown
            } else {
                Val::Int(group.count as i64)
            };
            take(&[Val::Id(i), value], true);
        } else {
            for &(target, sure) in &group.links {
                let j = g
                    .idx(target)
                    .ok_or_else(|| Error::invalid("missing derived target"))?;
                take(&[Val::Id(i), Val::Id(j as u32)], sure);
            }
        }
        Ok(())
    }
}
impl RowIndex for Snapshot {
    fn len(&self) -> usize {
        self.len
    }
    fn owners(&self) -> Option<usize> {
        Some(self.owners)
    }
    fn cost(&self, known: &[bool]) -> f64 {
        if known[0] {
            return (self.len() as f64 / self.owners.max(1) as f64).max(1.);
        }
        self.all.get().map_or(self.len() as f64, |r| r.cost(known))
    }
    fn read(&self, s: Option<&Setting>, known: &[Option<Val>], take: Take) -> Result<()> {
        let s = s.expect("derived index belongs to a setting");
        let g = &s.graph;
        if self.scalar && g.len() <= self.owners.saturating_mul(8) {
            if known[0].is_none() && self.scalars.get().is_none() {
                let data = Scalars::build(s, &self.groups)?;
                self.scalars.get_or_init(|| data);
            }
            if let Some(index) = self.scalars.get() {
                index.read(known, take);
                return Ok(());
            }
        }
        if let Some(owner) = &known[0] {
            if let Some(i) = owner.id()
                && let Some(n) = s.node(i)
                && let Some(group) = self.groups.get(n.id)
            {
                self.emit(g, i, group, &mut |r, sure| {
                    if known[1].as_ref().is_none_or(|v| v == &r[1]) {
                        take(r, sure)
                    }
                })?;
            }
            return Ok(());
        }
        // Reverse and unbound lookups can share the ordinary column indexes.
        if self.all.get().is_none() {
            let mut rows = Vec::with_capacity(self.len());
            for (pos, (&key, group)) in self.groups.iter().enumerate() {
                if pos % 1024 == 0 {
                    s.cx.progress.check()?;
                }
                let i = g
                    .idx(key)
                    .ok_or_else(|| Error::invalid("missing derived owner"))?;
                self.emit(g, i as u32, group, &mut |r, sure| {
                    rows.push((r.to_vec(), sure))
                })?;
            }
            rows.sort_unstable_by_key(|r| r.0[0].id());
            self.all.get_or_init(|| Rows::new(rows, 2));
        }
        self.all.get().unwrap().take(known, take);
        Ok(())
    }
}
