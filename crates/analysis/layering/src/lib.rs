//! Checks imports against the layers declared in `aperture.toml`.

use aperture_core::Abilities;
use aperture_core::dependence::Kind;
use aperture_core::layers::Layers;
use aperture_model::*;
use aperture_module_api::*;
use std::collections::{BTreeMap, BTreeSet};


pub struct Layering;
impl Analysis for Layering {
    fn applies(&self, c: &toml_value::Config) -> bool { !c.layers.is_empty() }
    fn manifest(&self) -> Manifest {
        Manifest::new("layering", "Which imports break the architecture declared in aperture.toml?").group("structure").words("architecture rules,boundaries,forbidden import")
            .param("view", "findings, or graph for the layers as they really are", "findings")
            .param("path", "directory or glob", "").param("write_baseline", "return fingerprints to accept as the baseline", false).part_of("problems")
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let c = cx.config;
        if c.layers.is_empty() { return Err(Error::invalid("no [[layer]] in aperture.toml; run `infer-layers` for a proposal")); }
        let layers = Layers::of(c)?;
        let ok = cx.scope()?;
        let g = cx.graph()?;
        let base: BTreeSet<String> = match &c.layering.baseline {
            Some(p) if !cx.params.bool("write_baseline") => cx.files.source(p).map(|s| serde_json::from_str(&s).map_err(|e| Error::invalid(format!("baseline {p}: {e}")))).transpose()?.unwrap_or_default(),
            _ => Default::default(),
        };
        let (mut items, mut weight, mut accepted) = (Vec::new(), BTreeMap::<(usize, usize), (u64, bool)>::new(), 0usize);
        let mut imported = BTreeSet::new();
        for e in g.edges().filter(|e| e.kind == EdgeKind::Imports) {
            let (a, b) = (g.node(e.src()).unwrap(), g.node(e.dst()).unwrap());
            if b.kind != NodeKind::File || !ok(&a) || c.layering.ignore_tests && cx.tests.file(a.path()) { continue; }
            let (mech, names) = e.detail().split_once(':').unwrap_or((e.detail(), ""));
            if c.layering.ignore_type_only && mech == "type-only" { continue; }
            let (Some(x), Some(y)) = (layers.at(a.path()), layers.at(b.path())) else { continue };
            if x == y { continue; }
            imported.insert((e.src(), e.dst()));
            let (from, to) = (&c.layers[x], &c.layers[y]);
            let bad = !layers.allows(x, y);
            let w = weight.entry((x, y)).or_default();
            w.0 += 1;
            w.1 |= bad;
            if !bad { continue; }
            // No line number: unrelated edits must not revive an accepted violation.
            let fp = format!("{:016x}", stable_hash_parts(&["layer", a.path(), b.path()]));
            if base.contains(&fp) { accepted += 1; continue; }
            let what = if names.is_empty() { String::new() } else { format!(" for {names}") };
            items.push(Finding::new("layer-violation", Severity::Error, Location { id: Some(a.id), path: a.path().to_string(), line: e.line }, format!("{} must not use {}: {} imports {}{what} ({mech})", from.name, to.name, a.path(), b.path()), fp));
        }
        // What is used by its full path, as `crate::a::run()`, needs no import.
        for t in cx.ties()?.iter().filter(|t| t.kind == Kind::Plain && t.imports == 0) {
            let (a, b) = (g.at(t.from as usize), g.at(t.to as usize));
            if b.kind != NodeKind::File || !ok(&a) || imported.contains(&(a.id, b.id)) || c.layering.ignore_tests && cx.tests.file(a.path()) { continue; }
            let (Some(x), Some(y)) = (layers.at(a.path()), layers.at(b.path())) else { continue };
            if x == y { continue; }
            let bad = !layers.allows(x, y);
            let w = weight.entry((x, y)).or_default();
            w.0 += 1;
            w.1 |= bad;
            if !bad { continue; }
            let fp = format!("{:016x}", stable_hash_parts(&["layer", a.path(), b.path()]));
            if base.contains(&fp) { accepted += 1; continue; }
            items.push(Finding::new("layer-violation", Severity::Error, Location { id: Some(a.id), path: a.path().to_string(), line: t.line }, format!("{} must not use {}: {} uses {} (without an import)", c.layers[x].name, c.layers[y].name, a.path(), b.path()), fp));
        }
        items.sort_by(|a, b| (&a.at.path, a.at.line, &a.message).cmp(&(&b.at.path, b.at.line, &b.message)));
        items.dedup_by(|a, b| a.fingerprint == b.fingerprint && a.at.line == b.at.line);
        let loose = g.files().filter(|(_, n)| !n.lang().is_empty() && ok(n) && layers.at(n.path()).is_none()).count();
        let mut r = match cx.params.str("view") {
            "findings" => Report::new("Layer violations", Shape::Findings { items }),
            "graph" => Report::new("Layers as built", Shape::Graph {
                vertices: c.layers.iter().map(|l| GraphVertex { id: l.name.clone(), label: l.name.clone(), group: None }).collect(),
                links: weight.iter().map(|((a, b), (w, bad))| GraphLink { from: c.layers[*a].name.clone(), to: c.layers[*b].name.clone(), label: if *bad { "violation".into() } else { String::new() }, weight: *w as f64 }).collect(),
            }),
            v => return Err(Error::invalid(format!("view `{v}`; use findings or graph"))),
        };
        if accepted > 0 { r = r.note(format!("{accepted} known violations are accepted by the baseline.")); }
        if loose > 0 { r = r.note(format!("{loose} source files belong to no layer and were not checked.")); }
        Ok(r)
    }
}

/// Proposes layers from the imports that exist.
pub struct InferLayers;
impl Analysis for InferLayers {
    fn manifest(&self) -> Manifest {
        Manifest::new("infer-layers", "What layers does the code already have, ignoring cycles?").group("structure").words("levels,topological order").param("depth", "directory depth to group by", 2u64).param("path", "directory or glob", "")
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let ok = cx.scope()?;
        let depth = cx.params.usize("depth").max(1);
        let group = |p: &str| aperture_core::dependence::group(p, depth);
        let g = cx.graph()?;
        let names: Vec<String> = g.files().filter(|(_, n)| !n.lang().is_empty() && ok(n)).map(|(_, n)| group(n.path())).collect::<BTreeSet<_>>().into_iter().collect();
        let ix: BTreeMap<&str, u32> = names.iter().enumerate().map(|(i, n)| (n.as_str(), i as u32)).collect();
        let mut w: BTreeMap<(u32, u32), u64> = BTreeMap::new();
        for e in g.edges().filter(|e| e.kind == EdgeKind::Imports) {
            let (a, b) = (g.node(e.src()).unwrap(), g.node(e.dst()).unwrap());
            if b.kind != NodeKind::File || cx.tests.file(a.path()) { continue; }
            if let (Some(x), Some(y)) = (ix.get(group(a.path()).as_str()), ix.get(group(b.path()).as_str())) && x != y { *w.entry((*x, *y)).or_default() += 1; }
        }
        let mut adj: Adjacency = vec![vec![]; names.len()];
        for (a, b) in w.keys() { adj[*a as usize].push(*b); }
        let comps = strongly_connected(&adj);
        let mut of = vec![0usize; names.len()];
        for (i, c) in comps.iter().enumerate() { for x in c { of[*x as usize] = i; } }
        // Components arrive with dependencies first, so one pass is enough.
        let mut level = vec![0usize; comps.len()];
        for (i, c) in comps.iter().enumerate() {
            level[i] = c.iter().flat_map(|x| &adj[*x as usize]).filter(|y| of[**y as usize] != i).map(|y| level[of[*y as usize]] + 1).max().unwrap_or(0);
        }
        let mut rows: Vec<Vec<serde_json::Value>> = (0..names.len()).map(|i| {
            let uses: Vec<&str> = adj[i].iter().map(|j| names[*j as usize].as_str()).collect();
            vec![level[of[i]].into(), names[i].clone().into(), uses.join(", ").into(), if comps[of[i]].len() > 1 { format!("cycle of {}", comps[of[i]].len()) } else { String::new() }.into()]
        }).collect();
        rows.sort_by(|a, b| b[0].as_u64().cmp(&a[0].as_u64()).then_with(|| a[1].as_str().cmp(&b[1].as_str())));
        Ok(Report::new("Layers found in imports", Shape::Table { columns: ["level", "module", "uses", "problem"].map(String::from).to_vec(), rows }).note("Level 0 uses nothing else. Members of a cycle share a level."))
    }
}
