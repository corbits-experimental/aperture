//! What Git cannot tell you: history in terms of symbols.

use aperture_engine::{Engine, parse_place};
use aperture_model::*;
pub use aperture_module_api::{Changes, SymbolChange};
use aperture_store_api::*;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::Serialize;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SymbolRevision { #[serde(flatten)] pub commit: Commit, pub change: String, pub path: String, pub name: String, pub signature: String, pub lines: u32 }
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BlameShare { pub author: String, pub lines: usize, pub share: f64, pub last_change: i64 }
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Blame { pub path: String, pub start_line: u32, pub end_line: u32, pub authors: Vec<BlameShare>, pub newest: Option<BlameLine>, pub oldest: Option<BlameLine>, pub commits: usize }
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Backfill { pub commits: usize, pub versions: usize, pub distinct_blobs: usize, pub points: usize, pub ms: u64 }

type Ff = Arc<FileFacts>;
fn metric(d: &DefFact, m: &str) -> f64 { d.metrics.iter().find(|x| x.0 == m).map_or(0.0, |x| x.1) }

const MOVES: Limit = Limit::new("history_moves", 20, "Moves from file to file through which the history of a symbol is followed.").within(1, 100_000);
pub const LIMITS: &[&Limit] = &[&MOVES];
/// What [`aperture_engine::Modules::changes`] asks for.
pub fn changes(e: &Engine, from: &str, to: Option<&str>) -> Result<Changes> { History(e).changes(from, to) }

/// Where an import leads, as far as its text says: a path without extension.
fn place(specifier: &str, path: &str) -> String {
    let mut up: Vec<&str> = path.split('/').collect();
    up.pop();
    let dots = specifier.len() - specifier.trim_start_matches('.').len();
    if dots == 0 { return specifier.replace("::", "/"); }
    if !specifier.contains('/') && specifier != "." && specifier != ".." {
        // Python: one dot is this package, each other one a level up.
        up.truncate(up.len().saturating_sub(dots - 1));
        up.extend(specifier[dots..].split('.').filter(|x| !x.is_empty()));
    } else { for x in specifier.split('/') { match x { "" | "." => {} ".." => { up.pop(); } x => up.push(x) } } }
    up.join("/")
}
/// Could both be the same place, one of them written in full?
fn leads(a: &str, b: &str) -> bool {
    let parts = |x: &str| -> Vec<String> {
        // `p.util`, `p/util.py` and `p/util/index.ts`.
        let x = if x.contains('/') { let (d, f) = x.rsplit_once('/').unwrap_or(("", x)); format!("{d}/{}", f.split('.').next().unwrap_or(f)) } else { match x.rsplit_once('.') { Some((a, "py" | "js" | "ts" | "tsx" | "jsx" | "mjs" | "rs" | "go")) => a.into(), _ => x.replace('.', "/") } };
        let mut v: Vec<String> = x.split('/').filter(|x| !x.is_empty()).map(Into::into).collect();
        if v.len() > 1 && matches!(v.last().map(String::as_str), Some("index" | "__init__" | "mod")) { v.pop(); }
        v
    };
    let (a, b) = (parts(a), parts(b));
    a.ends_with(&b) || b.ends_with(&a)
}
/// Names in the code of `d` that both files import, but from different places,
/// and those that each file defines for itself, but not alike.
fn rebound((a, was, d): (&FileFacts, &str, &DefFact), (b, now): (&FileFacts, &str), came: &dyn Fn(&str, &str, &str) -> bool) -> Vec<String> {
    let inside = |s: &Span| s.start >= d.span.start && s.end <= d.span.end;
    // Relative to where it is written, in words whose meaning depends on more than the path.
    let import = |f: &FileFacts, path: &str, x: &str| f.imports.iter().filter(|m| m.in_def.is_none() && !["self", "super", "crate"].iter().any(|s| m.specifier.split("::").next() == Some(s)))
        .find_map(|m| m.names.iter().find(|n| n.alias == x).map(|n| (place(&m.specifier, path), n.name.clone(), m.specifier.clone())));
    let own = |f: &FileFacts, x: &str| f.defs.iter().find(|y| y.parent.is_none() && y.name == x && y.kind != SymbolKind::Impl).map(|y| y.ast_hash);
    let names: std::collections::BTreeSet<&str> = a.refs.iter().filter(|r| inside(&r.span)).map(|r| if r.qualifier == NONE { a.name(r.name) } else { a.name(r.qualifier).split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$').next().unwrap_or("") }).filter(|x| !x.is_empty() && *x != d.name).collect();
    names.into_iter().filter_map(|x| {
        if let (Some(p), Some(q)) = (import(a, was, x), import(b, now, x)) {
            return ((!leads(&p.0, &q.0) || p.1 != q.1) && !came(&p.1, &p.0, &q.0)).then(|| if p.1 != q.1 { format!("{x}: {} of {}, now {} of {}", p.1, p.2, q.1, q.2) } else { format!("{x}: {}, now {}", p.2, q.2) });
        }
        (own(a, x)? != own(b, x)?).then(|| format!("{x}: that of {was}, now that of {now}"))
    }).collect()
}
/// Moved with its file and otherwise the same: told from the others until the end.
const ALONG: &str = "moved along";
/// A project through time.
pub struct History<'a>(pub &'a Engine);
impl History<'_> {
    fn vcs(&self) -> Result<&dyn Vcs> { self.0.stores().vcs.as_deref().ok_or_else(|| Error::invalid("not a Git repository")) }

    /// Commits that changed one symbol, newest first, through renames and moves.
    pub fn symbol(&self, target: &str, limit: usize) -> Result<Vec<SymbolRevision>> {
        let v = self.vcs()?;
        let n = self.0.select(target)?;
        let (mut path, mut q, kind) = (n.path.clone(), n.qname.clone(), n.sub.clone());
        let mut out: Vec<SymbolRevision> = Vec::new();
        let mut before_commit: Option<String> = None;
        // Each round follows one file; a move to another file starts the next.
        'file: for _ in 0..self.0.config().limits.size(&MOVES) {
            let mut log = v.file_history(&path, usize::MAX)?;
            if let Some(c) = &before_commit {
                let Some(i) = log.iter().position(|x| x.commit.id == *c) else { break };
                log.drain(..i);
            }
            let want: Vec<(String, BlobId)> = log.iter().flat_map(|c| &c.changes).flat_map(|c| [c.new_blob.map(|b| (c.path.clone(), b)), c.old_blob.map(|b| (c.old_path.clone().unwrap_or_else(|| c.path.clone()), b))].into_iter().flatten().chain(c.others.iter().map(|b| (c.path.clone(), *b))).collect::<Vec<_>>()).collect();
            let got = self.0.facts_for(&want)?;
            let facts: FxHashMap<BlobId, Ff> = want.iter().zip(got).filter_map(|(w, f)| Some((w.1, f?))).collect();
            let find = |f: &FileFacts, q: &str| (0..f.defs.len()).filter(|i| f.defs[*i].kind.as_str() == kind && f.qualified_name(*i) == q).max_by_key(|i| f.defs[*i].nodes);
            for c in &log {
                let Some(ch) = c.changes.iter().find(|x| x.path == path) else { continue };
                let new = ch.new_blob.and_then(|b| facts.get(&b));
                let old = ch.old_blob.and_then(|b| facts.get(&b));
                let Some((nf, ni)) = new.and_then(|f| Some((f, find(f, &q)?))) else {
                    // A branch beside the one it was written on. Before it was
                    // written there is nothing to find: that commit ends this.
                    if ch.new_blob.is_some() && !out.is_empty() { continue; }
                    if let Some(p) = &ch.old_path { path = p.clone(); }
                    continue;
                };
                let d = &nf.defs[ni];
                let rev = |change: &str| SymbolRevision { commit: c.commit.clone(), change: change.into(), path: path.clone(), name: q.clone(), signature: d.signature.clone(), lines: nf.line_of(d.span.end) - nf.line_of(d.span.start) + 1 };
                let as_in = |f: &FileFacts, i: usize| { let o = &f.defs[i]; o.signature == d.signature && o.text_hash == d.text_hash };
                // A merge that has it as one of its parents did nothing to it.
                let others: Vec<(&Ff, usize)> = ch.others.iter().filter_map(|b| { let f = facts.get(b)?; Some((f, find(f, &q)?)) }).collect();
                if others.iter().any(|(f, i)| as_in(f, *i)) { continue; }
                let same = old.and_then(|f| Some((f, find(f, &q)?))).or(others.first().copied());
                match same {
                    Some((of, oi)) => {
                        let o = &of.defs[oi];
                        if o.signature != d.signature { out.push(rev("signature")); } else if o.ast_hash != d.ast_hash { out.push(rev("modified")); } else if o.text_hash != d.text_hash { out.push(rev("text")); }
                    }
                    None => {
                        // Renamed within the file?
                        let gone = |f: &FileFacts, i: usize| nf.defs.iter().enumerate().all(|(j, x)| x.kind != f.defs[i].kind || nf.qualified_name(j) != f.qualified_name(i));
                        if let Some((of, oi)) = old.and_then(|f| twin(f, d).filter(|i| gone(f, *i)).map(|i| (f, i))) {
                            out.push(rev("renamed"));
                            q = of.qualified_name(oi);
                        } else {
                            // Moved from another file in the same commit?
                            let all = v.diff(&format!("{}^", c.commit.id), Some(&c.commit.id)).unwrap_or_default();
                            let others: Vec<(String, BlobId)> = all.iter().filter(|x| x.path != path).filter_map(|x| Some((x.old_path.clone().unwrap_or_else(|| x.path.clone()), x.old_blob?))).collect();
                            let fs = self.0.facts_for(&others)?;
                            let src = others.iter().zip(&fs).find_map(|(w, f)| { let f = f.as_ref()?; Some((w.0.clone(), f.qualified_name(twin(f, d)?))) });
                            // Or edited on the way, as `diff` tells it?
                            let src = match src { None => self.pairs(&all)?.into_iter().map(|x| x.0).find(|x| x.change != "added" && x.change != "removed" && x.path == path && x.name == q && x.kind == kind).map(|x| (x.old_path.unwrap_or_else(|| path.clone()), x.old_name.unwrap_or_else(|| q.clone()))), src => src };
                            if let Some((p, oq)) = src.filter(|(p, oq)| (p, oq) != (&path, &q)) {
                                if p == path { out.push(rev("renamed")); q = oq; if out.len() >= limit { break 'file; } continue; }
                                out.push(rev("moved"));
                                (path, q) = (p, oq);
                                if out.len() >= limit { break 'file; }
                                // Earlier changes happened in the other file.
                                let older = v.file_history(&path, usize::MAX)?;
                                let at = older.iter().position(|x| x.commit.time <= c.commit.time && x.commit.id != c.commit.id);
                                match at { Some(i) => before_commit = Some(older[i].commit.id.clone()), None => break 'file }
                                continue 'file;
                            }
                            out.push(rev("added"));
                            break 'file;
                        }
                    }
                }
                if out.len() >= limit { break 'file; }
                if let Some(p) = &ch.old_path { path = p.clone(); }
            }
            break;
        }
        out.truncate(limit);
        Ok(out)
    }

    pub fn blame(&self, target: &str) -> Result<Blame> {
        let v = self.vcs()?;
        let p = parse_place(target);
        let (path, range) = if self.0.has_file(&p.path) && p.column.is_none() { (p.path, p.start.zip(p.end)) } else { let n = self.0.select(target)?; (n.path, Some((n.line, n.end_line))) };
        let lines = v.blame(None, &path, range.as_slice(), false)?;
        let mut by: FxHashMap<&str, (usize, i64)> = FxHashMap::default();
        for l in &lines { let e = by.entry(&l.author).or_default(); e.0 += 1; e.1 = e.1.max(l.time); }
        let mut authors: Vec<BlameShare> = by.into_iter().map(|(a, (n, t))| BlameShare { author: a.into(), lines: n, share: n as f64 / lines.len() as f64, last_change: t }).collect();
        authors.sort_by(|a, b| b.lines.cmp(&a.lines).then(a.author.cmp(&b.author)));
        let commits = lines.iter().map(|l| &l.commit).collect::<FxHashSet<_>>().len();
        Ok(Blame { path, start_line: lines.first().map_or(0, |l| l.line), end_line: lines.last().map_or(0, |l| l.line), authors, newest: lines.iter().max_by_key(|l| l.time).cloned(), oldest: lines.iter().min_by_key(|l| l.time).cloned(), commits })
    }

    /// Symbols added, removed, moved, renamed or changed between two revisions.
    /// A file that moved takes what is in it along: that is one change, of
    /// kind `file`, and what is in it is only listed if it changed besides, or
    /// if `each` asks for it.
    pub fn diff(&self, from: &str, to: Option<&str>, each: bool) -> Result<Vec<SymbolChange>> {
        let c = self.changes(from, to)?;
        let split = |p: &str| p.rsplit_once('/').map_or((String::new(), p.to_string()), |(d, n)| (d.into(), n.into()));
        let files = c.files.iter().filter(|f| self.0.language(&f.path).is_some()).filter_map(|f| {
            let old = f.old_path.as_ref().filter(|o| **o != f.path)?;
            let ((d, n), (e, m)) = (split(&f.path), split(old));
            Some(SymbolChange { change: if d == e { "renamed" } else { "moved" }.into(), kind: "file".into(), old_name: (n != m).then_some(m), name: n, path: f.path.clone(), old_path: Some(old.clone()), ..Default::default() })
        });
        Ok(files.chain(c.symbols.iter().cloned()).chain(c.along.iter().filter(|_| each).cloned()).collect())
    }
    /// Files that changed; without `to`, up to what is indexed now, which
    /// includes files Git does not track yet.
    fn changed_files(&self, from: &str, to: Option<&str>) -> Result<Vec<FileChange>> {
        let v = self.vcs()?;
        let mut files = v.diff(from, to)?;
        if to.is_some() { return Ok(files); }
        let now = self.0.versions();
        for f in &mut files { if f.kind != ChangeKind::Deleted { f.new_blob = now.get(&f.path).copied(); } }
        let known: FxHashSet<String> = v.files_at(from)?.into_iter().map(|f| f.0).chain(files.iter().map(|f| f.path.clone())).collect();
        files.extend(now.into_iter().filter(|(p, _)| !known.contains(p)).map(|(path, b)| FileChange { kind: ChangeKind::Added, path, old_path: None, old_blob: None, new_blob: Some(b), others: vec![] }));
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(files)
    }
    /// What became of the symbols in files that changed, each with its place
    /// among those of its name in the file.
    fn pairs(&self, files: &[FileChange]) -> Result<Vec<(SymbolChange, usize)>> {
        let olds: Vec<Option<(String, BlobId)>> = files.iter().map(|c| Some((c.old_path.clone().unwrap_or_else(|| c.path.clone()), c.old_blob?))).collect();
        let news: Vec<Option<(String, BlobId)>> = files.iter().map(|c| Some((c.path.clone(), c.new_blob?))).collect();
        let load = |x: &[Option<(String, BlobId)>]| -> Result<Vec<Option<Ff>>> {
            let want: Vec<(String, BlobId)> = x.iter().flatten().cloned().collect();
            let mut got = self.0.facts_for(&want)?.into_iter();
            Ok(x.iter().map(|o| o.as_ref().and_then(|_| got.next().flatten())).collect())
        };
        let (of, nf) = (load(&olds)?, load(&news)?);
        // `nth`: which of those of its name in the file.
        #[derive(Clone)] struct D { path: String, q: String, d: DefFact, nth: usize, file: usize }
        let (mut gone, mut fresh, mut out): (Vec<D>, Vec<D>, Vec<(SymbolChange, usize)>) = Default::default();
        let mk = |change: &str, a: Option<&D>, b: Option<&D>| { let x = b.or(a).unwrap(); (SymbolChange { change: change.into(), kind: x.d.kind.as_str().into(), name: x.q.clone(), path: x.path.clone(), old_path: a.zip(b).filter(|(a, b)| a.path != b.path).map(|(a, _)| a.path.clone()), old_name: a.zip(b).filter(|(a, b)| a.q != b.q).map(|(a, _)| a.q.clone()), before: a.map(|a| a.d.signature.clone()).unwrap_or_default(), after: b.map(|b| b.d.signature.clone()).unwrap_or_default(), exported: x.d.exported, was_exported: a.is_some_and(|a| a.d.exported), references: 0, id: None, line: None, rebound: vec![], complexity: (a.map_or(0, |a| metric(&a.d, "complexity") as u32), b.map_or(0, |b| metric(&b.d, "complexity") as u32)), measured: a.map(|a| a.d.metrics.clone()).unwrap_or_default() }, x.nth) };
        for i in 0..files.len() {
            let at = i;
            let list = |f: &Option<Ff>, p: &Option<(String, BlobId)>| -> Vec<D> { let mut seen: FxHashMap<String, usize> = FxHashMap::default(); match (f, p) { (Some(f), Some(p)) => f.defs.iter().enumerate().filter(|(_, d)| d.kind != SymbolKind::Impl).map(|(i, d)| { let mut d = d.clone(); let line = |at: u32| f.line_starts.partition_point(|s| *s <= at); d.metrics.push(("lines".into(), (line(d.span.end.saturating_sub(1).max(d.span.start)) - line(d.span.start) + 1) as f64)); let q = f.qualified_name(i); let n = seen.entry(q.clone()).or_insert(0); *n += 1; D { path: p.0.clone(), nth: *n - 1, q, d, file: at } }).collect(), _ => vec![] } };
            let (a, b) = (list(&of[i], &olds[i]), list(&nf[i], &news[i]));
            // Several of one name pair by what is the same: all of it, then the
            // parameters, as those of overloads, and then by their order.
            let mut named: FxHashMap<(&str, SymbolKind), Vec<usize>> = FxHashMap::default();
            for (j, y) in b.iter().enumerate() { named.entry((&y.q, y.d.kind)).or_default().push(j); }
            let mut twin: Vec<Option<usize>> = vec![None; a.len()];
            for same in [|x: &DefFact, y: &DefFact| x.ast_hash == y.ast_hash && x.signature == y.signature, |x: &DefFact, y: &DefFact| x.params_hash == y.params_hash, |_: &DefFact, _: &DefFact| true] {
                for (x, t) in a.iter().zip(&mut twin).filter(|(_, t)| t.is_none()) {
                    if let Some(v) = named.get_mut(&(x.q.as_str(), x.d.kind)) && let Some(j) = v.iter().position(|j| same(&x.d, &b[*j].d)) { *t = Some(v.remove(j)); }
                }
            }
            let mut paired = vec![false; b.len()];
            for (x, t) in a.into_iter().zip(twin) {
                let Some(y) = t.map(|j| { paired[j] = true; &b[j] }) else { gone.push(x); continue };
                if x.d.signature != y.d.signature { out.push(mk("signature", Some(&x), Some(y))) } else if x.d.ast_hash != y.d.ast_hash { out.push(mk("modified", Some(&x), Some(y))) } else if x.path != y.path { out.push(mk(ALONG, Some(&x), Some(y))) }
            }
            fresh.extend(b.into_iter().zip(paired).filter(|(_, p)| !p).map(|(y, _)| y));
        }
        // The same body elsewhere was moved or renamed. A small one is told by
        // its name as well; one that was edited on the way by its name and
        // what is left of its text, if no other could be meant.
        let mut by: FxHashMap<(u64, SymbolKind), Vec<usize>> = FxHashMap::default();
        let mut called: FxHashMap<(&str, SymbolKind), (Vec<usize>, usize)> = FxHashMap::default();
        for (i, f) in fresh.iter().enumerate() {
            by.entry((f.d.ast_hash, f.d.kind)).or_default().push(i);
            called.entry((&f.q, f.d.kind)).or_default().0.push(i);
        }
        for g in &gone { called.entry((&g.q, g.d.kind)).or_default().1 += 1; }
        let alike = |a: &DefFact, b: &DefFact| {
            if a.fingerprint.is_empty() || a.fingerprint.len() != b.fingerprint.len() { return a.signature == b.signature; }
            a.fingerprint.iter().zip(&b.fingerprint).filter(|(x, y)| x == y).count() * 10 >= a.fingerprint.len() * 3
        };
        // How much of the text is left, of 100, where that can be told.
        let left = |a: &DefFact, b: &DefFact| if a.fingerprint.is_empty() || a.fingerprint.len() != b.fingerprint.len() || a.nodes.min(b.nodes) < 20 { 0 } else { a.fingerprint.iter().zip(&b.fingerprint).filter(|(x, y)| x == y).count() * 100 / a.fingerprint.len() };
        let mut used = FxHashSet::default();
        let mut hits: Vec<Option<(usize, bool)>> = vec![None; gone.len()];
        for exact in [true, false] {
            for (n, g) in gone.iter().enumerate() {
                if hits[n].is_some() { continue; }
                let free = |v: &[usize]| v.iter().copied().filter(|i| !used.contains(i)).collect::<Vec<_>>();
                hits[n] = if exact {
                    let v = by.get(&(g.d.ast_hash, g.d.kind)).map(|v| free(v)).unwrap_or_default();
                    v.iter().copied().find(|i| fresh[*i].q == g.q).or(if g.d.nodes >= 8 { v.first().copied() } else { None }).map(|i| (i, true))
                } else {
                    match called.get(&(g.q.as_str(), g.d.kind)) { Some((v, 1)) if v.len() == 1 => free(v).first().copied().filter(|i| alike(&g.d, &fresh[*i].d)).map(|i| (i, false)), _ => None }
                };
                if let Some((i, _)) = hits[n] { used.insert(i); }
            }
        }
        // Another name and a small edit: only where nothing else comes near.
        let (olds, news): (Vec<usize>, Vec<usize>) = ((0..gone.len()).filter(|n| hits[*n].is_none() && gone[*n].d.kind.is_callable()).collect(), (0..fresh.len()).filter(|i| !used.contains(i) && fresh[*i].d.kind.is_callable()).collect());
        if olds.len() * news.len() <= 1_000_000 {
            let near = |n: usize| { let mut v: Vec<(usize, usize)> = news.iter().map(|i| (left(&gone[n].d, &fresh[*i].d), *i)).filter(|x| x.0 >= 50).collect(); v.sort_unstable_by(|a, b| b.cmp(a)); v };
            for &n in &olds {
                let v = near(n);
                let Some(&(l, i)) = v.first().filter(|x| x.0 >= 75 && v.get(1).is_none_or(|y| y.0 + 15 <= x.0)) else { continue };
                if olds.iter().any(|m| *m != n && left(&gone[*m].d, &fresh[i].d) + 15 > l) || !used.insert(i) { continue; }
                hits[n] = Some((i, false));
            }
        }
        for (g, hit) in gone.iter().zip(&hits) {
            let Some((i, same)) = hit else { out.push(mk("removed", Some(g), None)); continue };
            let f = &fresh[*i];
            // With an old path, `modified` and `signature` mean both.
            out.push(mk(if g.d.signature != f.d.signature && !same { "signature" } else if !same { "modified" } else if f.path != g.path { "moved" } else { "renamed" }, Some(g), Some(f)));
            if f.path != g.path && let (Some(a), Some(b)) = (&of[g.file], &nf[f.file]) {
                // What it uses may have moved in the same change.
                let came = |name: &str, from: &str, to: &str| gone.iter().zip(&hits).any(|(g, h)| g.q == name && h.is_some_and(|(i, _)| leads(from, &g.path) && leads(to, &fresh[i].path)));
                out.last_mut().expect("just added").0.rebound = rebound((a, &g.path, &g.d), (b, &f.path), &came);
            }
        }
        for (_, f) in fresh.iter().enumerate().filter(|(i, _)| !used.contains(i)) { out.push(mk("added", None, Some(f))); }
        Ok(out)
    }
    pub fn changes(&self, from: &str, to: Option<&str>) -> Result<Changes> {
        let files = self.changed_files(from, to)?;
        let mut out = self.pairs(&files)?;
        // Only the changed files matter, so the whole graph is not needed.
        let mut uses: FxHashMap<NodeId, usize> = FxHashMap::default();
        let paths: std::collections::BTreeSet<String> = out.iter().map(|c| c.0.path.clone()).collect();
        let names: FxHashSet<(&str, &str)> = out.iter().map(|c| (c.0.path.as_str(), c.0.name.as_str())).collect();
        let symbols: FxHashMap<NodeId, NodeRow> = self.0.nodes(&NodeQuery { kind: Some(NodeKind::Symbol), paths: Some(paths.into_iter().collect()), ..Default::default() })?
            .into_iter().filter(|n| names.contains(&(n.path.as_str(), n.qname.as_str()))).map(|n| (n.id, n)).collect();
        for ids in symbols.keys().copied().collect::<Vec<_>>().chunks(256) {
            for e in self.0.edges(&EdgeQuery { of: ids.to_vec(), direction: Direction::In, kinds: EdgeKind::USES.to_vec(), best_only: true })? {
                *uses.entry(e.dst).or_default() += 1;
            }
        }
        let mut at: FxHashMap<(&str, &str), Vec<&NodeRow>> = FxHashMap::default();
        for n in symbols.values() { at.entry((n.path.as_str(), n.qname.as_str())).or_default().push(n); }
        for v in at.values_mut() { v.sort_by_key(|n| (n.start, n.id)); }
        for (c, nth) in &mut out {
            let Some(v) = at.get(&(c.path.as_str(), c.name.as_str())) else { continue };
            let used = |n: &NodeRow| uses.get(&n.id).copied().unwrap_or(0);
            let own = v.get(*nth).unwrap_or(&v[0]);
            // Whoever uses an overload may be linked to another of its name.
            c.references = Some(used(own)).filter(|n| *n > 0 && c.change != "removed").unwrap_or_else(|| v.iter().map(|n| used(n)).sum());
            if c.change != "removed" { (c.id, c.line) = (Some(own.id), Some(own.line)); }
        }
        let mut out: Vec<SymbolChange> = out.into_iter().map(|c| c.0).collect();
        out.sort_by(|a, b| (&a.path, &a.name, &a.change).cmp(&(&b.path, &b.name, &b.change)));
        let (mut along, symbols): (Vec<_>, Vec<_>) = out.into_iter().partition(|c| c.change == ALONG);
        for c in &mut along { c.change = "moved".into(); }
        Ok(Changes { files, symbols, along })
    }

    /// Record per-file, per-symbol and repository metrics along first-parent
    /// history. Unchanged blobs are never parsed twice.
    pub fn backfill(&self, limit: usize) -> Result<Backfill> {
        let t0 = std::time::Instant::now();
        let v = self.vcs()?;
        let m = self.0.stores().metrics.as_ref().ok_or_else(|| Error::Unsupported("no metric store is configured".into()))?;
        let head = v.head()?.ok_or_else(|| Error::invalid("the repository has no commits"))?;
        let mut log = v.history(&head, limit)?;
        log.reverse();
        let Some(first) = log.first() else { return Ok(Default::default()) };
        let base = v.position(&head)? - (log.len() as i64 - 1);
        let start = v.files_at(&first.commit.id)?;
        let code = |p: &str| self.0.extractor(p).is_some();
        let mut want: Vec<(String, BlobId)> = start.into_iter().filter(|x| code(&x.0)).collect();
        let initial = want.len();
        for c in &log[1..] { want.extend(c.changes.iter().filter(|x| code(&x.path)).filter_map(|x| Some((x.path.clone(), x.new_blob?)))); }
        // Summaries, not facts, are kept: a long history may touch many blobs.
        #[derive(Clone, Default)] struct Sum { lines: f64, symbols: f64, complexity: f64, each: Vec<(String, f64)> }
        let mut sums: FxHashMap<(BlobId, u64), Arc<Sum>> = FxHashMap::default();
        for part in want.chunks(4000) {
            let part: Vec<(String, BlobId)> = part.iter().filter(|w| !sums.contains_key(&(w.1, self.0.extractor(&w.0).unwrap()))).cloned().collect();
            for (w, f) in part.iter().zip(self.0.facts_for(&part)?) {
                let Some(f) = f else { continue };
                let each: Vec<(String, f64)> = f.defs.iter().enumerate().filter(|(_, d)| d.kind.is_callable()).map(|(i, d)| (f.qualified_name(i), metric(d, "complexity"))).collect();
                sums.insert((w.1, self.0.extractor(&w.0).unwrap()), Arc::new(Sum { lines: f.lines() as f64, symbols: f.defs.len() as f64, complexity: each.iter().map(|e| e.1).sum(), each }));
            }
        }
        let mut live: FxHashMap<String, Arc<Sum>> = FxHashMap::default();
        let mut pts = Vec::new();
        let mut written = 0;
        for (i, c) in log.iter().enumerate() {
            let t = base + i as i64;
            let mut pt = |metric: &str, series: &str, value: f64| pts.push(MetricPoint { metric: metric.into(), series: series.into(), time: t, value });
            let touched: Vec<(String, Option<BlobId>)> = if i == 0 { want[..initial].iter().map(|(p, b)| (p.clone(), Some(*b))).collect() } else {
                c.changes.iter().flat_map(|x| x.old_path.iter().map(|p| (p.clone(), None)).chain([(x.path.clone(), x.new_blob)])).filter(|x| code(&x.0)).collect()
            };
            for (p, b) in touched {
                let s = b.and_then(|b| sums.get(&(b, self.0.extractor(&p)?)).cloned());
                let old = match &s { Some(s) => live.insert(p.clone(), s.clone()), None => live.remove(&p) };
                let z = s.unwrap_or_default();
                pt("file.lines", &p, z.lines);
                pt("file.complexity", &p, z.complexity);
                if i > 0 { pt("file.changes", &p, 1.0); }
                let was: FxHashMap<&str, f64> = old.iter().flat_map(|o| o.each.iter().map(|e| (e.0.as_str(), e.1))).collect();
                for (q, v) in &z.each { if was.get(q.as_str()) != Some(v) { pt("symbol.complexity", &format!("{p}#{q}"), *v); } }
            }
            pt("repo.files", "", live.len() as f64);
            pt("repo.lines", "", live.values().map(|s| s.lines).sum());
            pt("repo.symbols", "", live.values().map(|s| s.symbols).sum());
            pt("repo.complexity", "", live.values().map(|s| s.complexity).sum());
            pt("repo.time", "", c.commit.time as f64);
            if pts.len() > 50_000 { written += pts.len(); m.write(&pts)?; pts.clear(); }
        }
        written += pts.len();
        m.write(&pts)?;
        Ok(Backfill { commits: log.len(), versions: want.len(), distinct_blobs: sums.len(), points: written, ms: t0.elapsed().as_millis() as u64 })
    }
}
/// The definition in `f` with the same body as `d`, if unmistakable.
fn twin(f: &FileFacts, d: &DefFact) -> Option<usize> {
    if d.nodes < 8 { return None; }
    let v: Vec<usize> = (0..f.defs.len()).filter(|i| f.defs[*i].ast_hash == d.ast_hash && f.defs[*i].kind == d.kind).collect();
    v.iter().copied().find(|i| f.defs[*i].name == d.name).or(if v.len() == 1 { v.first().copied() } else { None })
}
