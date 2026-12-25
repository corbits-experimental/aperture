//! History inside files: which functions keep changing, and which commits
//! brought the bugs that later ones fixed.

use super::{base, past};
use aperture_model::*;
use aperture_module_api::*;
use aperture_store_api::*;
use rayon::prelude::*;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub struct FunctionHotspots;
impl Analysis for FunctionHotspots {
    fn manifest(&self) -> Manifest { base("function-hotspots", "Inside the files that change most, which functions keep changing?").group("bugs").words("churn of functions").param("files", "how many of the most changed files to open", 15u64).param("limit", "rows", 30u64) }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (g, ok) = (cx.graph()?, cx.scope()?);
        let past = past(cx)?;
        let (log, ch) = (&past.log, &past.files);
        let mut top: Vec<(Node<'_>, &Vec<usize>)> = g.files().filter(|(_, n)| ok(n) && !n.lang().is_empty()).filter_map(|(_, n)| Some((n, ch.get(n.path())?))).collect();
        top.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.path().cmp(b.0.path())));
        let opened = top.len().min(cx.params.usize("files"));
        let mut by_name: BTreeMap<(&str, &str), Node<'_>> = BTreeMap::new();
        for (_, n) in g.symbols().filter(|(_, n)| SymbolKind::parse(n.sub()).is_some_and(|k| k.is_callable())) { by_name.entry((n.path(), n.qname())).or_insert(n); }
        let mut items = vec![];
        for (n, cs) in &top[..opened] {
            let pairs: Vec<_> = past.touches(n.path()).into_iter().filter_map(|(i, c)| Some((i, c.old_blob?, c.new_blob?))).collect();
            let mut blobs: Vec<BlobId> = pairs.iter().flat_map(|p| [p.1, p.2]).collect();
            blobs.sort_unstable();
            blobs.dedup();
            let facts: BTreeMap<BlobId, _> = blobs.iter().copied().zip(cx.files.historical(n.path(), &blobs)?).collect();
            let mut changes: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
            for (i, a, b) in pairs {
                let hashes = |b: &BlobId| -> BTreeMap<String, u64> { facts[b].iter().flat_map(|f| f.defs.iter().enumerate().filter(|(_, d)| d.kind.is_callable()).map(|(i, d)| (f.qualified_name(i).to_string(), d.ast_hash ^ stable_hash(d.signature.as_bytes())))).collect() };
                let (old, new) = (hashes(&a), hashes(&b));
                for (q, h) in new { if old.get(&q).is_some_and(|o| *o != h) { changes.entry(q).or_default().insert(i); } }
            }
            for (q, c) in changes {
                let Some(s) = by_name.get(&(n.path(), q.as_str())) else { continue };
                let x = metric(s, "complexity").unwrap_or(1.0);
                let authors = c.iter().map(|i| &log[*i].commit.author).collect::<BTreeSet<_>>().len();
                items.push(rank(s, (c.len() as f64 * (1.0 + x).ln() * 10.0).round() / 10.0, [("changes", json!(c.len())), ("of_file_changes", json!(cs.len())), ("complexity", json!(x)), ("authors", json!(authors)), ("fixes", json!(c.iter().filter(|i| past.fix[**i]).count()))]));
            }
        }
        Ok(Report::ranking("Functions that keep changing", "score", items, cx.params.usize("limit")).note("score = changes × ln(1 + complexity). Counts edits to a function under its present name.").note(format!("Looked inside the {opened} most changed files, over {} commits.", log.len())))
    }
}

pub struct BugOrigins;
impl Analysis for BugOrigins {
    fn manifest(&self) -> Manifest { base("bug-origins", "Which earlier commits introduced the bugs that later commits fixed, and where? (SZZ)").group("bugs").words("SZZ,which commit introduced").param("fixes", "how many of the latest fixes to trace", 150u64).param("limit", "rows", 25u64) }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let ok = cx.within(cx.params.str("path"))?;
        let tests = cx.tests;
        let vcs = cx.vcs.ok_or_else(|| Error::invalid("not a Git repository"))?;
        let past = past(cx)?;
        let log = &past.log;
        let fixes: Vec<&CommitChanges> = log.iter().zip(&past.fix).filter(|(c, fix)| **fix && c.changes.len() <= 30).map(|x| x.0).take(cx.params.usize("fixes")).collect();
        // (introducing commit, path) → fixes that traced back to it
        let found: Vec<(String, String, usize)> = fixes.par_iter().enumerate().flat_map_iter(|(k, c)| {
            let before = format!("{}^", c.commit.id);
            let mut out = BTreeSet::new();
            let mut by: BTreeMap<String, Vec<(u32, u32)>> = BTreeMap::new();
            for h in vcs.hunks(&before, Some(&c.commit.id)).unwrap_or_default() { if h.old.1 > 0 && !tests.file(&h.path) && ok(&h.path) && cx.files.language(&h.old_path).is_some() { by.entry(h.old_path).or_default().push((h.old.0, h.old.0 + h.old.1 - 1)); } }
            for (p, ranges) in by {
                // Lines without code, such as comments, introduce nothing.
                let Some(src) = c.changes.iter().find(|x| x.old_path.as_deref().unwrap_or(&x.path) == p).and_then(|x| vcs.blobs(&[x.old_blob?]).ok()?.pop()?).and_then(|b| String::from_utf8(b).ok()) else { continue };
                let starts = line_starts(&src);
                let code: BTreeSet<u32> = cx.files.tokens(&p, &src).iter().flat_map(|t| {
                    let line = |at: u32| starts.partition_point(|s| *s <= at) as u32;
                    line(t.0.start)..=line(t.0.end - 1)
                }).collect();
                for l in vcs.blame(Some(&before), &p, &ranges, true).unwrap_or_default() { if code.contains(&l.line) { out.insert((l.commit, p.clone(), k)); } }
            }
            out
        }).collect();
        let known: BTreeMap<&str, &Commit> = log.iter().map(|c| (c.commit.id.as_str(), &c.commit)).collect();
        let (mut commits, mut files): (BTreeMap<&str, (BTreeSet<usize>, BTreeSet<&str>)>, BTreeMap<&str, BTreeSet<usize>>) = Default::default();
        for (c, p, k) in &found { let e = commits.entry(c).or_default(); e.0.insert(*k); e.1.insert(p); files.entry(p).or_default().insert(*k); }
        let limit = cx.params.usize("limit");
        let g = cx.graph()?;
        let rows: BTreeMap<&str, Node<'_>> = g.files().map(|(_, n)| (n.path(), n)).collect();
        let items = files.iter().filter_map(|(p, f)| Some(rank(rows.get(p)?, f.len() as f64, [])));
        let mut v: Vec<_> = commits.iter().filter_map(|(c, (f, p))| Some((known.get(c)?, f, p))).collect();
        v.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| b.0.time.cmp(&a.0.time)).then_with(|| a.0.id.cmp(&b.0.id)));
        let table = Report { omitted: v.len().saturating_sub(limit) as u64, ..Report::new("Commits that introduced them", Shape::Table {
            columns: ["commit", "author", "summary", "fixes traced here", "files", "days until first fix"].map(String::from).to_vec(),
            rows: v.iter().take(limit).map(|(c, f, p)| vec![json!(c.id[..c.id.len().min(12)]), json!(c.author), json!(c.summary), json!(f.len()), json!(p.len()), json!(f.iter().map(|k| (fixes[*k].commit.time - c.time).max(0) / 86_400).min())]).collect(),
        }) };
        Ok(Report::new("Origins of fixed bugs", Shape::Sections { sections: vec![Report::ranking("Files where fixed bugs began", "fixes", items, limit), table] })
            .note(format!("Traced {} fixes, recognized by their message, among {} commits, by blaming the code each fix removed or changed. Fixes that only add code cannot be traced, and a large refactoring may take the blame for older code.", fixes.len(), log.len())))
    }
}
