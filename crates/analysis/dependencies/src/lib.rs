//! Which files and directories depend on which, through what.

mod connection;
mod cycles;
pub use connection::Connection;
pub use cycles::{Cycles, LIMITS, measures};

use aperture_model::*;
use aperture_module_api::*;
use aperture_core::dependence::{self, Which, chosen, links};
use std::collections::BTreeSet;

fn common(m: Manifest) -> Manifest {
    dependence::params(m.param("depth", "directory depth to group by; 0 keeps files", 2u64).param("path", "directory or glob", ""))
}

pub struct Dependencies;
impl Analysis for Dependencies {
    fn manifest(&self) -> Manifest {
        common(Manifest::new("dependencies", "How do directories depend on each other, and on which packages?").group("structure").words("imports,matrix,DSM,packages,third party,external"))
            .param("view", "graph, matrix or packages", "graph").param("external", "include packages in the graph", false).param("limit", "most connected groups to keep", 60u64)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let view = cx.params.str("view");
        if view == "packages" {
            let ok = cx.scope()?;
            let g = cx.graph()?;
            let items = g.nodes().filter(|(_, n)| n.kind == NodeKind::Package).filter_map(|(i, n)| {
                let from: BTreeSet<&str> = g.inc(i).filter(|e| e.0.kind == EdgeKind::Imports && ok(&g.at(e.1))).map(|e| g.at(e.1).path()).collect();
                (!from.is_empty()).then(|| rank(&n, from.len() as f64, [("used_by", serde_json::json!(from.iter().take(5).collect::<Vec<_>>()))]))
            });
            return Ok(Report::ranking("Packages by importing files", "files", items, cx.params.usize("limit")));
        }
        if !matches!(view, "graph" | "matrix") { return Err(Error::invalid(format!("view `{view}`; use graph, matrix or packages"))); }
        let l = links(cx, Which { external: cx.params.bool("external") && view == "graph", ..chosen(&cx.params, cx.params.str("path"), cx.params.usize("depth")) })?;
        let mut degree = vec![0u64; l.nodes.len()];
        for ((a, b), w) in &l.weight { degree[*a] += w.0; degree[*b] += w.0; }
        let mut top: Vec<usize> = (0..l.nodes.len()).collect();
        top.sort_by_key(|i| (std::cmp::Reverse(degree[*i]), *i));
        top.truncate(cx.params.usize("limit"));
        let keep: BTreeSet<usize> = top.into_iter().collect();
        let order: Vec<usize> = l.order().into_iter().filter(|i| keep.contains(i)).collect();
        let mut r = if view == "matrix" {
            let values = order.iter().map(|a| order.iter().map(|b| l.weight.get(&(*a, *b)).map_or(0.0, |w| w.0 as f64)).collect()).collect();
            let names: Vec<String> = order.iter().map(|i| l.nodes[*i].clone()).collect();
            Report::new("Dependency matrix", Shape::Matrix { rows: names.clone(), columns: names, values }).note("A row imports from a column. Rows are ordered from the top layer down, so entries below the diagonal are cycles.")
        } else {
            Report::new("Dependencies", Shape::Graph {
                vertices: order.iter().map(|i| GraphVertex { id: l.nodes[*i].clone(), label: l.nodes[*i].clone(), group: None }).collect(),
                links: l.weight.iter().filter(|(k, _)| keep.contains(&k.0) && keep.contains(&k.1)).map(|(k, w)| GraphLink { from: l.nodes[k.0].clone(), to: l.nodes[k.1].clone(), label: w.1.iter().cloned().collect::<Vec<_>>().join(", "), weight: w.0 as f64 }).collect(),
            })
        };
        r.notes.extend(l.left_out());
        r.omitted = (l.nodes.len() - keep.len()) as u64;
        Ok(r)
    }
}

pub struct Coupling;
impl Analysis for Coupling {
    fn manifest(&self) -> Manifest { common(Manifest::new("coupling", "Which modules are most depended on, and which are most fragile?").group("structure").words("afferent,efferent,instability,fan-in,fan-out,relied on,leaned on")).param("limit", "rows", 40u64) }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let l = links(cx, chosen(&cx.params, cx.params.str("path"), cx.params.usize("depth")))?;
        let mut n = vec![(0u64, 0u64); l.nodes.len()];
        for (a, b) in l.weight.keys() { n[*a].1 += 1; n[*b].0 += 1; }
        let mut rows: Vec<(u64, Vec<serde_json::Value>)> = l.nodes.iter().zip(&n).map(|(m, (i, o))| {
            let inst = if i + o == 0 { 0.0 } else { *o as f64 / (i + o) as f64 };
            (i + o, vec![m.clone().into(), (*i).into(), (*o).into(), ((inst * 100.0).round() / 100.0).into()])
        }).collect();
        rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1[0].as_str().cmp(&b.1[0].as_str())));
        let omitted = rows.len().saturating_sub(cx.params.usize("limit")) as u64;
        rows.truncate(cx.params.usize("limit"));
        let mut r = Report::new("Coupling", Shape::Table { columns: ["module", "used by", "uses", "instability"].map(String::from).to_vec(), rows: rows.into_iter().map(|r| r.1).collect() }).note("instability = uses ÷ (uses + used by). Stable modules (near 0) should not depend on unstable ones (near 1).");
        r.notes.extend(l.left_out());
        r.omitted = omitted;
        Ok(r)
    }
}
