//! What is here, what is marked, and what nothing uses.

use aperture_core::Abilities;
use aperture_model::*;
use aperture_module_api::*;
use std::collections::BTreeMap;

pub struct Inventory;
impl Analysis for Inventory {
    fn manifest(&self) -> Manifest { Manifest::new("inventory", "What is in this project, by language?").group("project").words("languages,size,lines of code,statistics").param("path", "directory or glob", "") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let ok = cx.scope()?;
        let mut by: BTreeMap<&str, [u64; 6]> = BTreeMap::new();
        let g = cx.graph()?;
        for n in g.nodes().map(|n| n.1).filter(|n| ok(n) && !n.lang().is_empty()) {
            let r = by.entry(n.lang()).or_default();
            match n.kind {
                NodeKind::File => { r[0] += 1; r[1] += metric(&n, "lines").unwrap_or(0.0) as u64; }
                NodeKind::Symbol => match SymbolKind::parse(n.sub()) { Some(k) if k.is_callable() => r[2] += 1, Some(k) if k.is_type() => r[3] += 1, _ => r[4] += 1 },
                NodeKind::Comment => r[5] += 1,
                _ => {}
            }
        }
        let mut rows: Vec<Vec<serde_json::Value>> = by.into_iter().map(|(l, r)| std::iter::once(l.into()).chain(r.map(|x| x.into())).collect()).collect();
        rows.sort_by_key(|r| std::cmp::Reverse(r[2].as_u64()));
        Ok(Report::new("Inventory", Shape::Table { columns: ["language", "files", "lines", "functions", "types", "other symbols", "comments"].map(String::from).to_vec(), rows }))
    }
}

pub struct Unused;
impl Analysis for Unused {
    fn manifest(&self) -> Manifest {
        Manifest::new("unused", "Which symbols does nothing in this project use?").group("quality").words("dead code,unreferenced,remove").param("exported", "also list what a package offers, or may offer, to other projects", false).param("unsure", "also list what a use may mean that could not be linked", false).param("path", "directory or glob", "").param("limit", "rows", 100u64)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (g, ok, exported) = (cx.graph()?, cx.scope()?, cx.params.bool("exported"));
        let (offered, mut unknown) = (cx.surface()?, 0);
        let (doubted, unsure, mut maybe) = (cx.unlinked()?.doubted(&g), cx.params.bool("unsure"), 0);
        let mut items = Vec::new();
        for (i, n) in g.symbols() {
            let k = SymbolKind::parse(n.sub()).unwrap_or(SymbolKind::Other);
            // Members may satisfy interfaces, and entry points are run by name.
            if !ok(&n) || n.attrs().contains("\"framework\"") || k.is_member() || matches!(k, SymbolKind::Impl | SymbolKind::Module | SymbolKind::Other) || matches!(n.name(), "main" | "init" | "_" | "default") || n.name().starts_with("__") && n.name().ends_with("__") || n.name().starts_with("test") || n.name().starts_with("Test") || n.name().starts_with("Benchmark") { continue; }
            // What an `impl` says, such as `type Item`, is for its trait.
            let used = g.inc(i).any(|(e, j)| e.kind == EdgeKind::Contains && g.at(j).sub() == "impl") || g.inc(i).any(|(e, j)| e.kind.is_use() && !(g.at(j).sub() == "impl" && g.at(j).name() == n.name()) && !(g.at(j).path() == n.path() && n.start <= g.at(j).start && g.at(j).end <= n.end && g.at(j).kind == NodeKind::Symbol));
            if used { continue; }
            // Shown to other files is not yet offered to other projects.
            if n.exported && !exported { match offered.is_public(&g, cx.files, i) { Some(false) => {} Some(true) => continue, None => { unknown += 1; continue } } }
            let doubt = doubted.contains(&(i as u32));
            if doubt && !unsure { maybe += 1; continue; }
            items.push(Finding { guessed: doubt, ..Finding::new("unused-symbol", Severity::Note, location(&n), format!("{} {} has no known uses{}", n.sub(), n.qname(), if doubt { ", but its name is used where it could not be linked" } else { "" }), n.id.to_string()) });
        }
        let r = Report::findings("Unused symbols", items, cx.params.usize("limit")).note("Candidates only: reflection, macros, templates and framework conventions are invisible to static references.");
        let r = if maybe > 0 { r.note(format!("{maybe} more are left out: something of their name is used, and could not be linked; `unsure=true` lists them.")) } else { r };
        Ok(if unknown > 0 { r.note(format!("{unknown} more are exported, and no package says whether it offers them to other projects; `exported=true` lists them.")) } else { r })
    }
}

pub struct Markers;
impl Analysis for Markers {
    fn manifest(&self) -> Manifest { Manifest::new("markers", "Where are the TODO, FIXME, HACK and SAFETY comments?").group("quality").words("TODO,FIXME,HACK,tech debt").param("marker", "one marker, or empty for TODO, FIXME, HACK, XXX and BUG", "").param("path", "directory or glob", "").param("limit", "rows", 200u64).part_of("problems") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (ok, want) = (cx.scope()?, cx.params.str("marker"));
        let mut items = Vec::new();
        let g = cx.graph()?;
        for n in g.nodes().map(|n| n.1).filter(|n| n.kind == NodeKind::Comment && ok(n) && n.attrs().contains("markers")) {
            let a: serde_json::Value = serde_json::from_str(n.attrs()).unwrap_or_default();
            for m in a["markers"].as_array().into_iter().flatten().filter_map(|m| m.as_str()) {
                if if want.is_empty() { !["TODO", "FIXME", "HACK", "XXX", "BUG"].contains(&m) } else { !m.eq_ignore_ascii_case(want) } { continue; }
                let (off, l) = n.text().lines().enumerate().find(|(_, l)| l.contains(m)).unwrap_or((0, n.text()));
                items.push(Finding::new(m.to_lowercase(), if matches!(m, "FIXME" | "BUG" | "XXX") { Severity::Warning } else { Severity::Note }, Location { id: Some(n.id), path: n.path().to_string(), line: (n.line + off as u32).min(n.end_line) }, l.trim().chars().take(200).collect::<String>(), n.id.to_string()));
            }
        }
        Ok(Report::findings("Marked comments", items, cx.params.usize("limit")))
    }
}

/// Every other answer rests on what this one checks.
pub struct Doctor;
impl Analysis for Doctor {
    fn manifest(&self) -> Manifest { Manifest::new("doctor", "How well is this project understood: what could not be read, which imports lead nowhere, how many uses are linked?").group("project").words("index quality,unresolved imports,precision,diagnostics").param("path", "directory or glob", "").param("limit", "rows", 50u64) }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (g, ok) = (cx.graph()?, cx.scope()?);
        let mut items = Vec::new();
        let mut nowhere: BTreeMap<String, (Location, usize)> = BTreeMap::new();
        // Uses by language: all, linked for sure, linked by guess.
        let mut uses: BTreeMap<&str, [usize; 3]> = BTreeMap::new();
        // The graph has no lasting order, and the first import of a kind is shown.
        let mut files: Vec<(usize, Node<'_>)> = g.files().filter(|(_, n)| ok(n)).collect();
        files.sort_by(|a, b| a.1.path().cmp(b.1.path()));
        for (i, n) in files {
            let Some(x) = cx.files.facts(n.path()) else { continue };
            if x.parse_errors > 0 && !x.generated { items.push(Finding::new("syntax-error", Severity::Warning, location(&n), format!("{} could not be parsed; what is defined there may be missing", if x.parse_errors == 1 { "one place".into() } else { format!("{} places", x.parse_errors) }), format!("syntax:{}", n.path()))); }
            let known: Vec<u32> = g.out(i).filter(|(e, _)| e.kind == EdgeKind::Imports && *e.path() == *n.path()).map(|(e, _)| e.start).collect();
            // Rust imports from modules and enums of the same file, too.
            let inside = |s: &str| { let first = s.split("::").next().unwrap_or(s); matches!(first, "self" | "super") || x.defs.iter().any(|d| d.name == first) };
            for m in x.imports.iter().filter(|m| !m.specifier.is_empty() && !inside(&m.specifier) && !known.iter().any(|k| m.span.start <= *k && *k < m.span.end)) {
                nowhere.entry(m.specifier.clone()).or_insert_with(|| (Location::of(n.path(), x.line_of(m.span.start)), 0)).1 += 1;
            }
            uses.entry(n.lang()).or_default()[0] += x.refs.len();
        }
        items.extend(nowhere.into_iter().map(|(s, (at, n))| Finding::new("import-to-nowhere", Severity::Warning, at, format!("`{s}` leads to no file and no package{}", if n > 1 { format!(", here and in {} other imports", n - 1) } else { String::new() }), format!("nowhere:{s}"))));
        let mut placed = std::collections::HashSet::new();
        for e in g.edges().filter(|e| e.kind.is_use()) {
            let n = g.at(e.from);
            if !ok(&n) { continue; }
            if placed.insert((e.path(), e.start)) && let Some(u) = uses.get_mut(n.lang()) { u[if e.confidence() == Confidence::Heuristic { 2 } else { 1 }] += 1; }
        }
        let mut r = Report::findings("How well this project is understood", items, cx.params.usize("limit"));
        for (l, [all, sure, guess]) in uses.into_iter().filter(|u| u.1[0] > 0) {
            let of = |n: usize| (100 * n + all / 2) / all;
            r = r.note(format!("{l}: {}% of {all} uses lead to a definition in this project, {}% by a guess; the rest is about libraries, or of a type that cannot be told", of(sure + guess).min(100), of(guess)));
        }
        Ok(r)
    }
}

pub fn measures() -> Vec<std::sync::Arc<dyn ProjectMeasure>> {
    vec![measure(|_| MeasureInfo::count("public-names", "names that packages make public", Better::Neither), |cx| {
        let s = cx.surface()?;
        Ok(s.packages.iter().any(|p| p.entries.is_some()).then(|| s.all().count() as f64))
    })]
}
