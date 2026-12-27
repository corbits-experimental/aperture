//! Questions about code.

use crate::Engine;
use aperture_model::*;
use aperture_store_api::*;
use grep_matcher::Matcher;
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SymbolRef {
    pub id: NodeId, pub name: String, pub qualified_name: String, pub kind: String, pub path: String, pub line: u32, pub end_line: u32,
    pub signature: String, pub exported: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub doc: String,
}
impl From<Node<'_>> for SymbolRef {
    fn from(n: Node<'_>) -> Self {
        let kind = if n.kind == NodeKind::Symbol { n.sub() } else { n.kind.as_str() };
        let name = if n.kind == NodeKind::Package { n.qname() } else { n.name() };
        SymbolRef { id: n.id, name: name.into(), qualified_name: n.qname().into(), kind: kind.into(), path: n.path().into(), line: n.line, end_line: n.end_line, signature: n.signature().into(), exported: n.exported, doc: n.text().into() }
    }
}
impl From<&NodeRow> for SymbolRef { fn from(n: &NodeRow) -> Self { Node::from(n).into() } }
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct OutlineItem {
    #[serde(flatten)] pub symbol: SymbolRef,
    #[serde(skip_serializing_if = "Vec::is_empty")] pub children: Vec<OutlineItem>,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Read { pub path: String, pub start_line: u32, pub end_line: u32, pub total_lines: u32, pub text: String, pub truncated: bool, #[serde(skip_serializing_if = "Option::is_none")] pub symbol: Option<SymbolRef> }
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GrepMatch { pub path: String, pub line: u32, pub column: u32, pub text: String, #[serde(skip_serializing_if = "Option::is_none")] pub symbol: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")] pub before: Vec<String>, #[serde(skip_serializing_if = "Vec::is_empty")] pub after: Vec<String> }
#[derive(Clone, Debug, Default)]
pub struct GrepOptions { pub ignore_case: bool, pub literal: bool, pub glob: Vec<String>, pub context: usize, pub limit: usize }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Policy { #[default] Best, ExactOnly, All }
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Reference { pub path: String, pub line: u32, pub column: u32, pub text: String, pub kind: EdgeKind, pub confidence: Confidence, pub view: ViewId, #[serde(skip_serializing_if = "is_false")] pub import: bool, #[serde(rename = "in")] pub within: Option<SymbolRef> }
fn is_false(b: &bool) -> bool { !*b }
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Refs { pub symbol: SymbolRef, pub total: usize, pub by_confidence: BTreeMap<Confidence, usize>, pub references: Vec<Reference>,
    /// Set when no precise view covers the symbol's language.
    #[serde(skip_serializing_if = "Option::is_none")] pub caution: Option<String> }
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SearchHit { pub score: f32, #[serde(flatten)] pub node: SymbolRef }
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CommentItem { pub path: String, pub line: u32, pub end_line: u32, pub placement: String, pub text: String, #[serde(skip_serializing_if = "Vec::is_empty")] pub markers: Vec<String>, #[serde(skip_serializing_if = "Option::is_none")] pub symbol: Option<String> }
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Dependency { pub from: String, pub to: String, pub external: bool, pub mechanism: String, pub names: Vec<String>, pub line: u32, pub depth: u32 }
#[derive(Clone, Debug, Default)]
pub struct SymbolFilter { pub name: Option<String>, pub kind: Option<String>, pub path: Option<String>, pub exported: Option<bool>, pub limit: usize }

/// A parsed location such as `src/a.ts:10-20` or `src/a.ts:10:5`.
#[derive(Clone, Debug, PartialEq)]
pub struct Place { pub path: String, pub start: Option<u32>, pub end: Option<u32>, pub column: Option<u32> }
pub fn parse_place(s: &str) -> Place {
    let whole = Place { path: s.into(), start: None, end: None, column: None };
    let Some((head, tail)) = s.rsplit_once(':') else { return whole };
    if let Some((a, b)) = tail.split_once('-') && let (Ok(a), Ok(b)) = (a.parse(), b.parse()) {
        return Place { path: head.into(), start: Some(a), end: Some(b), column: None };
    }
    let Ok(n) = tail.parse::<u32>() else { return whole };
    if let Some((p, l)) = head.rsplit_once(':') && let Ok(l) = l.parse() {
        return Place { path: p.into(), start: Some(l), end: Some(l), column: Some(n) };
    }
    Place { path: head.into(), start: Some(n), end: Some(n), column: None }
}
fn globs(patterns: &[String]) -> Result<globset::GlobSet> {
    let mut b = globset::GlobSetBuilder::new();
    for p in patterns { b.add(globset::Glob::new(p).map_err(|e| Error::invalid(e.to_string()))?); }
    b.build().map_err(|e| Error::invalid(e.to_string()))
}

pub(crate) const LINE: Limit = Limit::new("line_length", 400, "Characters of a line that a text search shows.").within(1, 1_000_000);
impl Engine {
    fn in_paths(&self, paths: Vec<String>, kind: Option<NodeKind>) -> Result<Vec<NodeRow>> {
        self.nodes(&NodeQuery { paths: Some(paths), kind, ..Default::default() })
    }
    pub fn has_file(&self, path: &str) -> bool { self.blob_of(path).is_some() }
    pub(crate) fn need_file(&self, path: &str) -> Result<()> {
        if self.has_file(path) { return Ok(()); }
        let s = self.state.read().unwrap();
        let tail = path.rsplit('/').next().unwrap_or(path);
        let near: Vec<&str> = s.saved.files.iter().map(|f| f.path.as_str()).filter(|p| p.rsplit('/').next() == Some(tail)).take(5).collect();
        Err(Error::not_found(if near.is_empty() { format!("file {path} in the index") } else { format!("file {path} in the index; did you mean {}?", near.join(", ")) }))
    }

    /// Definitions of a file, or the exported ones of every file under a directory.
    pub fn outline(&self, path: &str) -> Result<Vec<OutlineItem>> {
        let path = path.trim_end_matches('/').trim_start_matches("./");
        let paths = if self.has_file(path) { vec![path.to_string()] } else {
            let pre = if path.is_empty() || path == "." { String::new() } else { format!("{path}/") };
            let v: Vec<String> = self.state.read().unwrap().saved.files.iter().filter(|f| f.key.is_some() && f.path.starts_with(&pre)).map(|f| f.path.clone()).collect();
            if v.is_empty() { self.need_file(path)?; }
            v
        };
        let dir = paths.len() != 1 || paths[0] != path;
        let mut rows = self.in_paths(paths, Some(NodeKind::Symbol))?;
        if dir { rows.retain(|r| r.exported && !r.qname.contains('.') && r.sub != "impl"); }
        // Outer definitions sort before the ones they contain.
        rows.sort_by(|a, b| a.path.cmp(&b.path).then(a.start.cmp(&b.start)).then(b.end.cmp(&a.end)).then(a.name_start.cmp(&b.name_start)));
        let mut root: Vec<OutlineItem> = Vec::new();
        let mut open: Vec<(OutlineItem, u32, String)> = Vec::new();
        fn close(open: &mut Vec<(OutlineItem, u32, String)>, root: &mut Vec<OutlineItem>) {
            let (i, _, _) = open.pop().unwrap();
            match open.last_mut() { Some(p) => p.0.children.push(i), None => root.push(i) }
        }
        for r in &rows {
            while open.last().is_some_and(|o| o.1 < r.end || o.2 != r.path) { close(&mut open, &mut root); }
            open.push((OutlineItem { symbol: r.into(), children: vec![] }, r.end, r.path.clone()));
        }
        while !open.is_empty() { close(&mut open, &mut root); }
        Ok(root)
    }

    /// Symbols by name (substring, or `*` globs), kind and path glob. Returns the total before the limit.
    pub fn symbols(&self, f: &SymbolFilter) -> Result<(Vec<SymbolRef>, usize)> {
        if let Some(k) = &f.kind && SymbolKind::parse(k).is_none() {
            return Err(Error::invalid(format!("unknown kind `{k}`; use one of {}", SymbolKind::ALL.map(|k| k.as_str()).join(", "))));
        }
        let path = f.path.as_ref().map(|p| globs(&[p.clone(), format!("{}/**", p.trim_end_matches('/'))])).transpose()?;
        let glob = f.name.as_ref().filter(|n| n.contains(['*', '?'])).map(|n| globs(std::slice::from_ref(n))).transpose()?;
        let low = f.name.as_ref().map(|n| n.to_lowercase());
        // Let the store narrow it down by the longest plain part of the pattern.
        let part = low.as_ref().and_then(|l| l.split(['*', '?', '[', ']', '{', '}', ',', '\\', '/']).max_by_key(|p| p.len()).filter(|p| p.is_ascii() && !p.is_empty() && !l.contains(['[', '{', '\\'])).map(String::from));
        let mut rows = self.nodes(&NodeQuery { kind: Some(NodeKind::Symbol), contains: part, ..Default::default() })?;
        rows.retain(|r| f.kind.as_ref().map_or(r.sub != "impl", |k| r.sub == *k) && f.exported.is_none_or(|e| r.exported == e)
            && path.as_ref().is_none_or(|p| p.is_match(&r.path))
            && match (&glob, &low) { (Some(g), _) => g.is_match(&r.name) || g.is_match(&r.qname), (_, Some(l)) => r.qname.to_lowercase().contains(l.as_str()), _ => true });
        // Exact names first, then prefixes, then the rest.
        let rank = |r: &NodeRow| match &low { Some(l) => { let n = r.name.to_lowercase(); if n == *l { 0 } else if n.starts_with(l.as_str()) { 1 } else if n.contains(l.as_str()) { 2 } else { 3 } } None => 0 };
        rows.sort_by(|a, b| rank(a).cmp(&rank(b)).then(a.path.cmp(&b.path)).then(a.start.cmp(&b.start)).then(a.id.cmp(&b.id)));
        Ok((rows.iter().take(f.limit).map(SymbolRef::from).collect(), rows.len()))
    }

    /// Find one symbol from an id, `path#Qualified.name`, `path:line[:col]`, or a name.
    pub fn select(&self, s: &str) -> Result<NodeRow> {
        if let Some(id) = NodeId::from_hex(s)
            && let Some(n) = self.nodes(&NodeQuery { ids: Some(vec![id]), ..Default::default() })?.pop() { return Ok(n); }
        let one = |mut v: Vec<NodeRow>, what: &str| -> Result<NodeRow> {
            v.sort_by(|a, b| a.path.cmp(&b.path).then(a.start.cmp(&b.start)));
            match v.len() {
                0 => Err(Error::not_found(format!("symbol {what}"))),
                1 => Ok(v.remove(0)),
                n => Err(Error::invalid(format!("`{what}` is ambiguous ({n} matches). Use one of:\n{}{}", v.iter().take(10).map(|r| format!("  {}  {} {} at {}:{}", r.id, r.sub, r.qname, r.path, r.line)).collect::<Vec<_>>().join("\n"), if n > 10 { "\n  …" } else { "" }))),
            }
        };
        if let Some((path, q)) = s.split_once('#') {
            self.need_file(path)?;
            let v: Vec<NodeRow> = self.in_paths(vec![path.into()], Some(NodeKind::Symbol))?.into_iter().filter(|r| r.sub != "impl").collect();
            let exact: Vec<_> = v.iter().filter(|r| r.qname == q).cloned().collect();
            return one(if exact.is_empty() { v.into_iter().filter(|r| r.name == q).collect() } else { exact }, s);
        }
        let p = parse_place(s);
        if p.start.is_some() && self.has_file(&p.path) {
            return self.goto(&p.path, p.start.unwrap(), p.column)?.into_iter().next().ok_or_else(|| Error::not_found(format!("symbol at {s}")));
        }
        if self.has_file(s) { return Err(Error::invalid(format!("`{s}` is a file, and this takes one definition, such as `{s}#NAME`; `outline {s}` lists what is in the file"))); }
        let name = s.rsplit(['.', ':']).next().unwrap_or(s);
        let want = s.replace("::", ".");
        let v = self.nodes(&NodeQuery { kind: Some(NodeKind::Symbol), name: Some(name.into()), ..Default::default() })?;
        let mut v: Vec<NodeRow> = v.into_iter().filter(|r| r.sub != "impl" && (r.qname == want || r.qname.ends_with(&format!(".{want}")))).collect();
        // A type and a member may share a name: a bare name means the outermost.
        let top = v.iter().map(|r| r.qname.matches('.').count()).min().unwrap_or(0);
        v.retain(|r| r.qname.matches('.').count() == top);
        one(v, s)
    }
    pub fn read(&self, target: &str, limit: usize) -> Result<Read> {
        let p = parse_place(target);
        let (path, range, symbol) = if self.has_file(&p.path) && p.column.is_none() { (p.path, p.start.zip(p.end), None) } else if !target.contains('#') && target.contains('/') && !target.contains(':') {
            self.need_file(target)?;
            unreachable!()
        } else { let n = self.select(target)?; (n.path.clone(), Some((n.line, n.end_line)), Some(SymbolRef::from(&n))) };
        let src = self.source(&path)?;
        let all: Vec<&str> = src.lines().collect();
        let total = all.len() as u32;
        let (a, b) = range.unwrap_or((1, total));
        if a == 0 || b < a { return Err(Error::invalid(format!("bad line range {a}-{b}; lines start at 1"))); }
        if a > total.max(1) { return Err(Error::invalid(format!("{path} has {total} lines"))); }
        let end = b.min(total);
        let stop = end.min((a - 1).saturating_add(limit as u32));
        Ok(Read { text: all[(a as usize - 1).min(all.len())..stop as usize].join("\n"), path, start_line: a, end_line: stop, total_lines: total, truncated: stop < end, symbol })
    }

    /// Regex search over live files, so results are never stale.
    pub fn grep(&self, pattern: &str, o: &GrepOptions) -> Result<(Vec<GrepMatch>, usize)> {
        use grep_searcher::{BinaryDetection, SearcherBuilder, Sink, SinkContext, SinkContextKind, SinkMatch};
        let m = grep_regex::RegexMatcherBuilder::new().case_insensitive(o.ignore_case).fixed_strings(o.literal).build(pattern).map_err(|e| Error::invalid(e.to_string()))?;
        let (inc, exc): (Vec<_>, Vec<_>) = o.glob.iter().cloned().partition(|g| !g.starts_with('!'));
        let (inc, exc) = (if inc.is_empty() { None } else { Some(globs(&inc)?) }, globs(&exc.iter().map(|g| g[1..].to_string()).collect::<Vec<_>>())?);
        let files: Vec<String> = self.state.read().unwrap().saved.files.iter().map(|f| f.path.clone()).filter(|p| inc.as_ref().is_none_or(|g| g.is_match(p)) && !exc.is_match(p)).collect();
        let most = self.config.limits.size(&LINE);
        struct S<'a> { path: &'a str, out: Vec<GrepMatch>, most: usize, m: &'a grep_regex::RegexMatcher, before: Vec<String> }
        fn show(b: &[u8], most: usize) -> String {
            let s = String::from_utf8_lossy(b);
            let s = s.trim_end_matches(['\n', '\r']);
            if s.chars().count() > most { s.chars().take(most).chain(['…']).collect() } else { s.into() }
        }
        impl Sink for S<'_> {
            type Error = std::io::Error;
            fn matched(&mut self, _: &grep_searcher::Searcher, x: &SinkMatch<'_>) -> std::result::Result<bool, Self::Error> {
                let col = self.m.find(x.bytes()).ok().flatten().map_or(0, |f| String::from_utf8_lossy(&x.bytes()[..f.start()]).chars().count());
                self.out.push(GrepMatch { path: self.path.into(), line: x.line_number().unwrap_or(0) as u32, column: col as u32 + 1, text: show(x.bytes(), self.most), symbol: None, before: std::mem::take(&mut self.before), after: vec![] });
                Ok(true)
            }
            fn context(&mut self, _: &grep_searcher::Searcher, c: &SinkContext<'_>) -> std::result::Result<bool, Self::Error> {
                match c.kind() { SinkContextKind::After => if let Some(l) = self.out.last_mut() { l.after.push(show(c.bytes(), self.most)) }, _ => self.before.push(show(c.bytes(), self.most)) }
                Ok(true)
            }
        }
        let mut all: Vec<GrepMatch> = files.par_iter().flat_map_iter(|p| {
            let mut s = S { most, path: p, out: vec![], m: &m, before: vec![] };
            let mut b = SearcherBuilder::new().binary_detection(BinaryDetection::quit(0)).line_number(true).before_context(o.context).after_context(o.context).build();
            let _ = b.search_path(&m, self.root.join(p), &mut s);
            s.out
        }).collect();
        let total = all.len();
        all.truncate(o.limit);
        let paths: FxHashSet<String> = all.iter().map(|x| x.path.clone()).collect();
        let mut by: FxHashMap<String, Vec<NodeRow>> = FxHashMap::default();
        for n in self.in_paths(paths.into_iter().collect(), Some(NodeKind::Symbol))? { by.entry(n.path.clone()).or_default().push(n); }
        for x in &mut all {
            x.symbol = by.get(&x.path).and_then(|v| v.iter().filter(|n| n.line <= x.line && x.line <= n.end_line).min_by_key(|n| n.end - n.start)).map(|n| n.qname.clone());
        }
        Ok((all, total))
    }

    pub fn search(&self, q: &str, kinds: &[NodeKind], limit: usize) -> Result<Vec<SearchHit>> {
        self.settle_text()?;
        let hits = self.stores.text.search(q, kinds, limit)?;
        let rows: FxHashMap<NodeId, NodeRow> = self.nodes(&NodeQuery { ids: Some(hits.iter().map(|h| h.id).collect()), ..Default::default() })?.into_iter().map(|n| (n.id, n)).collect();
        let notes = if kinds.is_empty() || kinds.contains(&NodeKind::Annotation) { self.annotations(&Default::default())? } else { vec![] };
        Ok(hits.into_iter().filter_map(|h| {
            if let Some(n) = rows.get(&h.id) { return Some(SearchHit { score: h.score, node: n.into() }); }
            let a = notes.iter().find(|a| crate::annotate::doc_id(&a.annotation.id) == h.id)?;
            Some(SearchHit { score: h.score, node: SymbolRef { id: a.symbol.unwrap_or(h.id), name: a.annotation.kind.clone(), qualified_name: a.annotation.id.clone(), kind: "annotation".into(), path: a.path.clone().unwrap_or_default(), line: a.line.unwrap_or(0), end_line: a.line.unwrap_or(0), signature: String::new(), exported: false, doc: a.annotation.body.clone() } })
        }).collect())
    }

    /// Definitions of whatever is at a position; without a column, the symbol
    /// defined on that line, else the innermost one around it.
    pub fn goto(&self, path: &str, line: u32, column: Option<u32>) -> Result<Vec<NodeRow>> {
        self.need_file(path)?;
        let rows = self.in_paths(vec![path.into()], Some(NodeKind::Symbol))?;
        let src = self.source(path)?;
        let starts = line_starts(&src);
        let Some(ls) = line.checked_sub(1).and_then(|l| starts.get(l as usize)).copied() else { return Err(Error::invalid(format!("{path} has {} lines", starts.len()))) };
        if let Some(c) = column {
            let text = src[ls as usize..].lines().next().unwrap_or("");
            let at = ls + text.char_indices().nth((c.max(1) - 1) as usize).map_or(text.len(), |x| x.0) as u32;
            let hit = |a: u32, b: u32| a <= at && at < b;
            if let Some(n) = rows.iter().filter(|n| hit(n.name_start, n.name_end)).min_by_key(|n| n.end - n.start) { return Ok(vec![n.clone()]); }
            let mut es: Vec<EdgeRow> = self.edges_in(path)?.into_iter().filter(|e| e.kind.is_use() && hit(e.start, e.end)).collect();
            if let Some(w) = es.iter().map(|e| e.end - e.start).min() {
                es.retain(|e| e.end - e.start == w);
                // An import statement binds many names: keep the one pointed at.
                let word: String = { let ok = |c: char| c.is_alphanumeric() || c == '_' || c == '$'; let i = at as usize; let a = src[..i].rfind(|c| !ok(c)).map_or(0, |x| x + src[x..].chars().next().unwrap().len_utf8()); src[a..].chars().take_while(|c| ok(*c)).collect() };
                let mut v = self.nodes(&NodeQuery { ids: Some(es.iter().map(|e| e.dst).collect()), ..Default::default() })?;
                if es[0].detail == "import" { v.retain(|n| n.name == word || word.is_empty()); }
                v.sort_by(|a, b| a.path.cmp(&b.path).then(a.start.cmp(&b.start)));
                return Ok(v);
            }
            return Ok(vec![]);
        }
        let on: Vec<&NodeRow> = rows.iter().filter(|n| n.sub != "impl" && starts.partition_point(|s| *s <= n.name_start) as u32 == line).collect();
        let pick = on.into_iter().max_by_key(|n| n.end - n.start).or_else(|| rows.iter().filter(|n| n.line <= line && line <= n.end_line).min_by_key(|n| n.end - n.start));
        Ok(pick.into_iter().cloned().collect())
    }

    pub fn refs(&self, target: &str, policy: Policy, kinds: &[EdgeKind], limit: usize) -> Result<Refs> {
        let n = self.select(target)?;
        let kinds = if kinds.is_empty() { EdgeKind::USES.to_vec() } else { kinds.to_vec() };
        let mut es = self.edges(&EdgeQuery { of: vec![n.id], direction: Direction::In, kinds, best_only: policy == Policy::Best })?;
        if policy == Policy::ExactOnly { es.retain(|e| e.confidence == Confidence::Exact); }
        es.sort_by(|a, b| (&a.path, a.start, std::cmp::Reverse(a.confidence)).cmp(&(&b.path, b.start, std::cmp::Reverse(b.confidence))));
        if policy != Policy::All { es.dedup_by(|a, b| a.path == b.path && a.start == b.start && a.kind == b.kind); }
        let mut by = BTreeMap::new();
        es.iter().for_each(|e| *by.entry(e.confidence).or_default() += 1);
        let total = es.len();
        es.truncate(limit);
        let src: FxHashMap<NodeId, NodeRow> = self.nodes(&NodeQuery { ids: Some(es.iter().map(|e| e.src).collect()), ..Default::default() })?.into_iter().map(|n| (n.id, n)).collect();
        let mut text: FxHashMap<String, (String, Vec<u32>)> = FxHashMap::default();
        let references = es.iter().map(|e| {
            let (s, starts) = text.entry(e.path.to_string()).or_insert_with(|| { let s = self.source(&e.path).unwrap_or_default(); let l = line_starts(&s); (s, l) });
            let ls = starts.get(e.line as usize - 1).copied().unwrap_or(0) as usize;
            let line: String = s.get(ls..).unwrap_or("").lines().next().unwrap_or("").trim().chars().take(200).collect();
            Reference { path: e.path.to_string(), line: e.line, column: s.get(ls..e.start as usize).map_or(0, |x| x.chars().count()) as u32 + 1, text: line, kind: e.kind, confidence: e.confidence, view: e.view, import: e.detail == "import", within: src.get(&e.src).map(|n| SymbolRef { doc: String::new(), ..n.into() }) }
        }).collect();
        let exact = self.in_paths(vec![n.path.clone()], Some(NodeKind::File))?.first().is_some_and(|f| f.seen_by(ViewId::Scip));
        let caution = (!exact).then(|| format!("No precise index covers {}; these come from name resolution and may miss dynamic or inferred uses.", n.path));
        Ok(Refs { symbol: (&n).into(), total, by_confidence: by, references, caution })
    }

    /// Callers (`In`), at the line of the call, or callees (`Out`), at that of
    /// their definition, as a tree of at most `depth` levels;
    /// whether `limit` cut it, and how many of its ends go on further down.
    pub fn calls(&self, target: &str, dir: Direction, depth: u32, limit: usize) -> Result<(TreeNode, bool, usize)> {
        let n = self.select(target)?;
        let g = self.code_graph()?;
        let v = self.kept(&g).index.get("dispatch", || Ok(Dispatch::new(&g)))?;
        // How a call is known: linked, by dynamic dispatch, or guessed from a name.
        const BY_TYPE: &str = " (dynamic dispatch)";
        const GUESS: &str = " (a guess from the name)";
        let told = |e: &Edge<'_>| if e.confidence() > Confidence::Heuristic { "" } else { GUESS };
        let callers = |i: usize| g.inc(i).filter(|e| e.0.kind == EdgeKind::Calls);
        let next = |i: usize| {
            let mut next: Vec<(usize, &'static str, u32)> = match dir {
                Direction::In => callers(i).map(|(e, j)| (j, told(&e), e.line)).chain(v.above(i).flat_map(callers).map(|(e, j)| (j, BY_TYPE, e.line))).collect(),
                Direction::Out => g.out(i).filter(|e| e.0.kind == EdgeKind::Calls).flat_map(|(e, j)| std::iter::once((j, told(&e), 0)).chain(v.below(j).map(|o| (o, BY_TYPE, 0)))).collect(),
            };
            next.sort_by_key(|(j, may, line)| (g.at(*j).path().to_string(), g.at(*j).start, *j, *may, *line));
            next.dedup();
            next
        };
        /// `up`: whom this was found from. `again`: what is below it stands elsewhere.
        struct Found { i: usize, up: usize, may: &'static str, lines: Vec<u32>, below: Vec<usize>, again: bool, recurs: bool, left_out: usize }
        let start = g.idx(n.id).ok_or_else(|| Error::not_found("symbol in graph"))?;
        let mut all = vec![Found { i: start, up: 0, may: "", lines: vec![], below: vec![], again: false, recurs: false, left_out: 0 }];
        let (mut level, mut left, mut cut, mut open, depth) = (vec![0], limit, false, 0, depth.min(32));
        let mut seen: FxHashSet<usize> = [start].into_iter().collect();
        // Step by step, and what is known before guesses, so that a limit
        // leaves out what is furthest and least certain.
        for step in 0..=depth {
            let mut found: Vec<Found> = vec![];
            for &up in &level {
                let next = next(all[up].i);
                if step == depth { open += usize::from(next.iter().any(|n| n.0 != all[up].i)); continue; }
                for same in next.chunk_by(|a, b| a.0 == b.0) {
                    let (i, may, line) = same[0];
                    let mut lines: Vec<u32> = same.iter().map(|x| x.2).filter(|l| *l != line).collect();
                    lines.sort_unstable();
                    lines.dedup();
                    lines.insert(0, line);
                    found.push(Found { i, up, may, lines, below: vec![], again: false, recurs: false, left_out: 0 });
                }
            }
            let known = found.iter().filter(|f| f.may != GUESS).count();
            let (mut sure, mut guessed) = (left.min(known), left.saturating_sub(known));
            level.clear();
            for mut f in found {
                let (up, at) = (f.up, all.len());
                let room = if f.may == GUESS { &mut guessed } else { &mut sure };
                if *room == 0 { cut = true; all[up].left_out += 1; continue; }
                (*room, left) = (*room - 1, left - 1);
                let mut p = up;
                f.recurs = loop { if all[p].i == f.i { break true } if p == 0 { break false } p = all[p].up; };
                f.again = !f.recurs && !seen.insert(f.i);
                all[up].below.push(at);
                if !f.recurs && !f.again { level.push(at); }
                all.push(f);
            }
        }
        fn tree(g: &CodeGraph, all: &[Found], at: usize, told: &mut FxHashSet<usize>) -> TreeNode {
            let (f, r) = (&all[at], g.at(all[at].i));
            let mut label = if r.qname().is_empty() { r.name() } else { r.qname() }.to_string();
            if f.recurs { label.push_str(" (recursive)"); } else if f.again { label.push_str(if told.contains(&f.i) { " (shown above)" } else { " (shown below)" }); } else { told.insert(f.i); }
            label.push_str(f.may);
            if f.lines.len() > 1 { label.push_str(&format!(" (also in line {})", f.lines[1..].iter().map(u32::to_string).collect::<Vec<_>>().join(", "))); }
            if f.left_out > 0 { label.push_str(&format!(" ({} more not shown)", f.left_out)); }
            // Whoever looks for a call wants its line, not that of the function around it.
            let line = f.lines.first().copied().filter(|l| *l > 0).unwrap_or(r.line);
            TreeNode { label, size: 1.0, color: 0.0, at: Some(Location { id: Some(r.id), path: r.path().to_string(), line }), children: f.below.iter().map(|b| tree(g, all, *b, told)).collect() }
        }
        Ok((tree(&g, &all, 0, &mut Default::default()), cut, open))
    }

    /// Import edges from (`Out`) or into (`In`) a file or package, transitively up to `depth`.
    pub fn dependencies(&self, path: &str, dir: Direction, depth: u32, mechanism: Option<&str>) -> Result<Vec<Dependency>> {
        let id = if self.has_file(path) { crate::resolve::file_id(path) } else {
            let packages = self.nodes(&NodeQuery { kind: Some(NodeKind::Package), ..Default::default() })?;
            packages.iter().find(|n| n.qname == path || n.name == path).map(|n| n.id).ok_or_else(|| self.need_file(path).err().unwrap_or(Error::not_found(path)))?
        };
        let g = self.graph_near(id, &[dir], &[EdgeKind::Imports], depth.max(1))?;
        let start = g.idx(id).ok_or_else(|| Error::not_found(path))?;
        let mut out = Vec::new();
        let mut seen: FxHashSet<usize> = [start].into_iter().collect();
        let mut level = vec![start];
        for d in 1..=depth.max(1) {
            let mut next = Vec::new();
            for i in level {
                let es: Vec<(Edge<'_>, usize)> = match dir { Direction::Out => g.out(i).collect(), Direction::In => g.inc(i).collect() };
                for (e, j) in es.into_iter().filter(|e| e.0.kind == EdgeKind::Imports) {
                    let (m, names) = e.detail().split_once(':').unwrap_or((e.detail(), ""));
                    if mechanism.is_some_and(|x| x != m) { continue; }
                    let (a, b) = if dir == Direction::Out { (i, j) } else { (j, i) };
                    out.push(Dependency { from: g.at(a).qname().to_string(), to: g.at(b).qname().to_string(), external: g.at(b).kind == NodeKind::Package, mechanism: m.into(), names: names.split(',').filter(|n| !n.is_empty()).map(String::from).collect(), line: e.line, depth: d });
                    if seen.insert(j) { next.push(j); }
                }
            }
            level = next;
        }
        out.sort_by(|a, b| (a.depth, &a.from, a.line, &a.to).cmp(&(b.depth, &b.from, b.line, &b.to)));
        Ok(out)
    }

    /// Comments of a file, line range, symbol, or (with an empty target) everywhere.
    pub fn comments(&self, target: &str, marker: Option<&str>, limit: usize) -> Result<(Vec<CommentItem>, usize)> {
        let p = parse_place(target);
        let mut on: Option<NodeRow> = None;
        let rows = if target.is_empty() { self.nodes(&NodeQuery { kind: Some(NodeKind::Comment), ..Default::default() })? } else if self.has_file(&p.path) && p.column.is_none() {
            let mut v = self.in_paths(vec![p.path.clone()], Some(NodeKind::Comment))?;
            if let (Some(a), Some(b)) = (p.start, p.end) { v.retain(|c| c.line <= b && a <= c.end_line); }
            v
        } else {
            let n = self.select(target)?;
            let docs: FxHashSet<NodeId> = self.edges(&EdgeQuery { of: vec![n.id], direction: Direction::In, kinds: vec![EdgeKind::Documents], best_only: true })?.into_iter().map(|e| e.src).collect();
            let v = self.in_paths(vec![n.path.clone()], Some(NodeKind::Comment))?.into_iter().filter(|c| docs.contains(&c.id) || (n.start <= c.start && c.end <= n.end)).collect();
            on = Some(n);
            v
        };
        let mk = |r: &NodeRow| serde_json::from_str::<serde_json::Value>(&r.attrs).ok().and_then(|v| v["markers"].as_array().map(|a| a.iter().filter_map(|m| m.as_str().map(String::from)).collect::<Vec<_>>())).unwrap_or_default();
        let mut rows: Vec<(NodeRow, Vec<String>)> = rows.into_iter().map(|r| { let m = mk(&r); (r, m) }).filter(|(_, m)| marker.is_none_or(|x| if x == "any" { !m.is_empty() } else { m.iter().any(|y| y.eq_ignore_ascii_case(x)) })).collect();
        rows.sort_by(|a, b| a.0.path.cmp(&b.0.path).then(a.0.start.cmp(&b.0.start)));
        let total = rows.len();
        rows.truncate(limit);
        let owners: FxHashMap<NodeId, NodeId> = self.edges(&EdgeQuery { of: rows.iter().map(|r| r.0.id).collect(), direction: Direction::Out, kinds: vec![EdgeKind::Documents], best_only: true })?.into_iter().map(|e| (e.src, e.dst)).collect();
        let names: FxHashMap<NodeId, String> = self.nodes(&NodeQuery { ids: Some(owners.values().copied().collect()), ..Default::default() })?.into_iter().map(|n| (n.id, n.qname)).collect();
        let _ = on;
        Ok((rows.into_iter().map(|(r, markers)| CommentItem { symbol: owners.get(&r.id).and_then(|i| names.get(i)).cloned(), path: r.path, line: r.line, end_line: r.end_line, placement: r.sub, text: r.text, markers }).collect(), total))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn places() {
        let p = |s| { let p = parse_place(s); (p.path, p.start, p.end, p.column) };
        assert_eq!(p("a/b.ts"), ("a/b.ts".into(), None, None, None));
        assert_eq!(p("a.ts:3"), ("a.ts".into(), Some(3), Some(3), None));
        assert_eq!(p("a.ts:3-9"), ("a.ts".into(), Some(3), Some(9), None));
        assert_eq!(p("a.ts:3:9"), ("a.ts".into(), Some(3), Some(3), Some(9)));
        assert_eq!(p("Foo::bar"), ("Foo::bar".into(), None, None, None));
    }
}
