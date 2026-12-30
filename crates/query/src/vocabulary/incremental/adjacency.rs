//! Bind file edges to graph adjacency during incremental evaluation. The
//! producer supplies the same membership and certainty test as its batch.
use super::{
    Arc, CodeGraph, Database, Edge, EdgeKind, ImportFilter, NodeKind, Relation, Result, Setting,
    Supplier, Take, Val,
    reads::{Local, Reads},
};
struct Adjacency {
    name: String,
    graph: Arc<CodeGraph>,
    filter: ImportFilter,
}
impl Relation for Adjacency {
    fn name(&self) -> &str {
        &self.name
    }
    fn columns(&self) -> &[&'static str] {
        &["source", "target"]
    }
    fn cost(&self, known: &[bool]) -> Option<f64> {
        Some(if known.contains(&true) {
            4.
        } else {
            self.graph.len() as f64 + 5.
        })
    }
    fn rows(&self, known: &[Option<Val>], _: &[bool], take: Take) -> Result<()> {
        let g = &self.graph;
        let mut emit = |e: Edge<'_>| {
            let row = [Val::Id(e.from as u32), Val::Id(e.to as u32)];
            if e.kind == EdgeKind::Imports
                && known
                    .iter()
                    .zip(&row)
                    .all(|(k, v)| k.as_ref().is_none_or(|x| x == v))
                && g.at(e.from).kind == NodeKind::File
                && g.at(e.to).kind == NodeKind::File
                && let Some(sure) = (self.filter)(g, &e)
            {
                take(&row, sure);
            }
        };
        match (&known[0], &known[1]) {
            (Some(Val::Id(i)), _) if g.is(*i as usize) => {
                g.leaving(*i as usize, true).for_each(&mut emit)
            }
            (_, Some(Val::Id(i))) if g.is(*i as usize) => {
                g.reaching(*i as usize, true).for_each(&mut emit)
            }
            (None, None) => {
                for (i, _) in g.files() {
                    g.leaving(i, true).for_each(&mut emit);
                }
            }
            _ => {}
        }
        Ok(())
    }
}
impl Reads<'_> {
    pub(super) fn bind(&self, s: &Setting, db: &mut Database, inputs: &[Arc<dyn Supplier>]) {
        let exists = self.local.iter().flatten().filter_map(|r| {
            if let Local::Exists(name, _) | Local::SelfLink(name, _) = r {
                Some(*name)
            } else {
                None
            }
        });
        let names: std::collections::BTreeSet<_> = self
            .edges
            .iter()
            .chain(&self.reach)
            .map(|e| e.0)
            .chain(exists)
            .collect();
        for name in names {
            if let Some(filter) = inputs.iter().find_map(|p| p.import_filter(name)) {
                db.replace(Adjacency {
                    name: name.into(),
                    graph: s.graph.clone(),
                    filter,
                });
            }
        }
    }
}
