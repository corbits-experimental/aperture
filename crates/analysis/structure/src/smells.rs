//! Signs that the architecture is strained, each an analysis of its own.
//! [`Smells`] collects whatever offers itself as one.

use crate::{depends, dir, load, nested, turned};
use aperture_model::*;
use aperture_module_api::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub struct Smells;
impl Analysis for Smells {
    fn manifest(&self) -> Manifest {
        Manifest::new("smells", "Where is the architecture strained: cycles between directories, hubs, dependencies on less stable code, and oversized directories?").group("structure").words("architecture smells,design problems").param("path", "directory or glob", "").param("limit", "rows", 60u64)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (items, notes) = cx.merged(&[("limit", 100_000.into())], &|_, _| true);
        let mut r = Report::findings("Architecture smells", items, cx.params.usize("limit")).note("Tests, and ties between a directory and its own parts, are left out; `cycles` shows the exact loops.");
        r.notes.extend(notes);
        Ok(r)
    }
}

#[derive(Default)]
struct Dir { lines: u64, files: u64, to: BTreeSet<String>, from: BTreeSet<String>, first: String }
impl Dir {
    /// Outgoing ÷ all dependencies: high means it follows others' changes.
    fn instability(&self) -> f64 { self.to.len() as f64 / (self.to.len() + self.from.len()).max(1) as f64 }
    fn at(&self) -> Location { Location { id: None, path: self.first.clone(), line: 0 } }
}
/// What directories use each other, computed once per request.
fn dirs(cx: &AnalysisContext) -> Result<Arc<BTreeMap<String, Dir>>> { dirs_of(cx, cx.params.str("path")) }
fn dirs_of(cx: &AnalysisContext, path: &str) -> Result<Arc<BTreeMap<String, Dir>>> {
    cx.shared(&format!("directories {path}"), || {
        let g = cx.graph()?;
        let f = crate::load_from(cx, &g, path, false)?;
        let mut dirs: BTreeMap<String, Dir> = BTreeMap::new();
        for n in &f.files { let d = dirs.entry(dir(n.path()).into()).or_default(); d.lines += n.end_line as u64; d.files += 1; if d.first.is_empty() { d.first = n.path().to_string(); } }
        for (i, j, _) in &f.links {
            let (a, b) = (dir(f.files[*i as usize].path()), dir(f.files[*j as usize].path()));
            if !nested(a, b) { dirs.get_mut(a).unwrap().to.insert(b.into()); dirs.get_mut(b).unwrap().from.insert(a.into()); }
        }
        Ok(dirs)
    })
}
fn smell(id: &str, q: &str) -> Manifest { Manifest::new(id, q).group("structure").param("path", "directory or glob", "").param("limit", "rows", 60u64).part_of("smells") }
fn finding(rule: &str, severity: Severity, at: Location, name: &str, message: String) -> Finding { Finding::new(rule, severity, at, message, format!("{:016x}", stable_hash_parts(&[rule, name]))) }
/// Limits come from the project itself, with floors for small ones.
fn high(v: impl Iterator<Item = usize>, floor: usize) -> usize { let mut v: Vec<usize> = v.collect(); v.sort_unstable(); v.get(v.len() * 95 / 100).copied().unwrap_or(0).max(floor) }
const HUBS: &str = "Hubs are in the top 5% for both directions.";

pub struct HubFiles;
impl Analysis for HubFiles {
    fn manifest(&self) -> Manifest { smell("hub-files", "Through which files do changes both arrive and leave?").param("least", "fewest dependencies in each direction", 8u64) }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let g = cx.graph()?;
        let f = load(cx, &g, false)?;
        let to = depends(&f);
        let (from, least) = (turned(&to), cx.params.usize("least"));
        let (hi, ho) = (high(from.iter().map(Vec::len), least), high(to.iter().map(Vec::len), least));
        let items = f.files.iter().enumerate().filter(|(i, _)| from[*i].len() >= hi && to[*i].len() >= ho)
            .map(|(i, n)| finding("hub-file", Severity::Warning, location(n), n.path(), format!("{} files depend on it and it depends on {}: changes arrive and leave here", from[i].len(), to[i].len())));
        Ok(Report::findings("Hub files", items, cx.params.usize("limit")).note(HUBS))
    }
}

pub struct HubDirectories;
impl Analysis for HubDirectories {
    fn manifest(&self) -> Manifest { smell("hub-directories", "Through which directories do changes both arrive and leave?").param("least", "fewest dependencies in each direction", 5u64) }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (dirs, least) = (dirs(cx)?, cx.params.usize("least"));
        let (hi, ho) = (high(dirs.values().map(|d| d.from.len()), least), high(dirs.values().map(|d| d.to.len()), least));
        let items = dirs.iter().filter(|(_, d)| d.from.len() >= hi && d.to.len() >= ho).map(|(p, d)| finding("hub-directory", Severity::Warning, d.at(), p, format!("{p}: {} directories depend on it and it depends on {}", d.from.len(), d.to.len())));
        Ok(Report::findings("Hub directories", items, cx.params.usize("limit")))
    }
}

pub struct LargeDirectories;
impl Analysis for LargeDirectories {
    fn manifest(&self) -> Manifest { smell("large-directories", "Which directories have outgrown the others?").param("above", "lines up to this are fine", 10_000u64).param("times", "how many times the typical directory", 10u64) }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let dirs = dirs(cx)?;
        let mut sizes: Vec<u64> = dirs.values().map(|d| d.lines).collect();
        sizes.sort_unstable();
        let typical = sizes.get(sizes.len() / 2).copied().unwrap_or(0);
        let items = dirs.iter().filter(|(_, d)| d.lines > cx.params.usize("above") as u64 && d.lines > typical * cx.params.usize("times") as u64)
            .map(|(p, d)| finding("large-directory", Severity::Note, d.at(), p, format!("{p}: {} lines in {} files, {} times the typical directory", d.lines, d.files, d.lines / typical.max(1))));
        Ok(Report::findings("Large directories", items, cx.params.usize("limit")))
    }
}

/// Code that many rely on should rely on what changes less.
pub struct UnstableDependencies;
impl Analysis for UnstableDependencies {
    fn manifest(&self) -> Manifest { smell("unstable-dependencies", "Which widely used directories depend on less stable ones?") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let dirs = dirs(cx)?;
        let items = dirs.iter().filter_map(|(p, d)| {
            let (me, of) = (d.instability(), |t: &String| dirs[t.as_str()].instability());
            let bad: Vec<&String> = d.to.iter().filter(|t| of(t) > me + 0.2).collect();
            if d.from.len() < 3 || bad.is_empty() || bad.len() * 10 < d.to.len() * 3 { return None; }
            let worst = bad.iter().max_by(|a, b| of(a).total_cmp(&of(b)).then(b.cmp(a)))?;
            Some(finding("unstable-dependency", Severity::Note, d.at(), p, format!("{p} (instability {me:.2}, used by {}) depends on less stable {worst} ({:.2}){}", d.from.len(), of(worst), if bad.len() > 1 { format!(" and {} more", bad.len() - 1) } else { String::new() })))
        });
        Ok(Report::findings("Dependencies on less stable code", items, cx.params.usize("limit")).note("Instability = outgoing ÷ all dependencies of a directory."))
    }
}

pub struct DirectoryCycles;
impl Analysis for DirectoryCycles {
    fn manifest(&self) -> Manifest { smell("directory-cycles", "Which directories depend on each other in circles?") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        // A circle that also runs through other directories counts too.
        let (dirs, own) = (dirs_of(cx, "")?, cx.within(cx.params.str("path"))?);
        let names: Vec<&str> = dirs.keys().map(String::as_str).collect();
        let to: Adjacency = dirs.values().map(|d| d.to.iter().map(|t| names.binary_search(&t.as_str()).unwrap() as u32).collect()).collect();
        let items = strongly_connected(&to).into_iter().filter(|c| c.len() > 1 && c.iter().any(|i| own(names[*i as usize]))).map(|mut c| {
            c.sort_unstable();
            let shown: Vec<&str> = c.iter().take(6).map(|i| names[*i as usize]).collect();
            finding("directory-cycle", Severity::Warning, dirs[shown[0]].at(), &c.iter().map(|i| names[*i as usize]).collect::<Vec<_>>().join("\n"), format!("{} directories depend on each other: {}{}", c.len(), shown.join(", "), if c.len() > 6 { ", …" } else { "" }))
        });
        Ok(Report::findings("Cycles between directories", items, cx.params.usize("limit")))
    }
}
