//! Knowledge attached to code, and whether it still applies.

use aperture_engine::{Engine, SymbolRef, TextSource, now, parse_place};
use aperture_model::*;
use aperture_module_api::Params;
use aperture_store_api::*;
use rustc_hash::FxHashMap;
use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Debug, Default)]
pub struct AnnotationFilter { pub target: Option<String>, pub kind: Option<String>, pub status: Option<Freshness>, pub author: Option<String> }
#[derive(Clone, Debug, Serialize)]
pub struct PlanItem { pub symbol: SymbolRef, pub score: f64, /// Why it is listed: `missing` or `stale`.
    pub reason: String }

fn doc_id(id: &str) -> NodeId { NodeId::of(&["annotation", id]) }
fn text_hash(s: &str) -> u64 { stable_hash(s.split_whitespace().collect::<Vec<_>>().join(" ").as_bytes()) }

/// Annotated nodes, indexed once per listing.
struct Lookup<'a> { by_hash: FxHashMap<u64, Vec<&'a NodeRow>>, by_name: FxHashMap<(&'a str, &'a str), Vec<&'a NodeRow>> }

/// The annotations of a project.
pub struct Annotations<'a>(pub &'a Engine);
impl Annotations<'_> {
    fn file_hash(&self, path: &str) -> Result<u64> {
        let mut v = self.0.nodes(&NodeQuery { paths: Some(vec![path.into()]), kind: Some(NodeKind::Symbol), ..Default::default() })?;
        if v.is_empty() { return Ok(text_hash(&self.0.source(path)?)); }
        // Comments and layout do not count; code does.
        v.sort_by_key(|n| (n.start, n.name_start));
        let mut h = StableHasher::default();
        v.iter().for_each(|n| { h.write(n.qname.as_bytes()); h.write_u64(n.ast_hash) });
        Ok(h.finish())
    }
    pub fn add(&self, target: &str, kind: &str, body: &str, data: Option<Value>, author: &str) -> Result<ResolvedAnnotation> {
        self.add_as(&new_annotation_id(), target, kind, body, data, author)
    }
    /// Annotate under an id chosen by the caller, who may then safely repeat
    /// the request when the answer got lost.
    pub fn add_as(&self, id: &str, target: &str, kind: &str, body: &str, data: Option<Value>, author: &str) -> Result<ResolvedAnnotation> {
        if id.len() != 20 || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) { return Err(Error::invalid("an annotation id has 20 hexadecimal digits")); }
        if let Some(a) = self.0.stores().annotations.load()?.into_iter().find(|a| a.id == id) {
            if a.kind != kind.trim() || a.body != body { return Err(Error::invalid(format!("annotation {id} exists and says something else"))); }
            return Ok(self.locate(vec![a])?.remove(0));
        }
        if kind.trim().is_empty() || body.trim().is_empty() { return Err(Error::invalid("an annotation needs a kind and a body")); }
        let p = parse_place(target);
        let (target, target_hash) = if matches!(target, "" | ".") { (Target::Repo, 0) } else if self.0.has_file(&p.path) && p.column.is_none() {
            match (p.start, p.end) {
                (Some(a), Some(b)) => {
                    let r = self.0.read(target, usize::MAX >> 33)?;
                    (Target::Range { path: p.path, start_line: a, end_line: b.min(r.end_line) }, text_hash(&r.text))
                }
                _ => { let h = self.file_hash(&p.path)?; (Target::File { path: p.path }, h) }
            }
        } else { let n = self.0.select(target)?; (Target::Symbol { id: n.id, path: n.path, qname: n.qname, kind: n.sub }, n.ast_hash) };
        let created = now();
        let a = Annotation { id: id.into(), target, kind: kind.trim().into(), body: body.into(), data, author: author.into(), created: created / 1_000_000_000, target_hash };
        self.0.stores().annotations.append(&AnnotationEntry::Put(a.clone()))?;
        self.0.stores().text.update(&[], &[doc(&a)])?;
        Ok(self.locate(vec![a])?.remove(0))
    }
    pub fn remove(&self, id: &str) -> Result<()> {
        if !self.0.stores().annotations.load()?.iter().any(|a| a.id == id) { return Err(Error::not_found(format!("annotation {id}"))); }
        self.0.stores().annotations.append(&AnnotationEntry::Remove { id: id.into() })?;
        self.0.stores().text.update(&[doc_id(id)], &[])
    }
    /// Mark an annotation as reviewed against the current code.
    pub fn confirm(&self, id: &str, body: Option<&str>) -> Result<ResolvedAnnotation> {
        let r = self.list(&Default::default())?.into_iter().find(|a| a.annotation.id == id).ok_or_else(|| Error::not_found(format!("annotation {id}")))?;
        if r.status == Freshness::Orphaned { return Err(Error::invalid("its target no longer exists; annotate the new target instead")); }
        let mut a = r.annotation;
        if let Some(b) = body { a.body = b.into(); }
        match &mut a.target {
            Target::Repo => {}
            Target::File { path } => a.target_hash = self.file_hash(path)?,
            Target::Range { path, start_line, end_line } => {
                if let Some(l) = r.line { *end_line = l + (*end_line - *start_line); *start_line = l; }
                a.target_hash = text_hash(&self.0.read(&format!("{path}:{start_line}-{end_line}"), usize::MAX >> 33)?.text);
            }
            Target::Symbol { id, path, qname, kind } => {
                let n = self.0.select(&r.symbol.unwrap().to_string())?;
                (*id, *path, *qname, *kind, a.target_hash) = (n.id, n.path, n.qname, n.sub, n.ast_hash);
            }
        }
        self.0.stores().annotations.append(&AnnotationEntry::Put(a.clone()))?;
        self.0.stores().text.update(&[], &[doc(&a)])?;
        Ok(self.locate(vec![a])?.remove(0))
    }
    /// Find each annotation's target in the current code.
    fn locate(&self, all: Vec<Annotation>) -> Result<Vec<ResolvedAnnotation>> {
        let ids: Vec<NodeId> = all.iter().filter_map(|a| match &a.target { Target::Symbol { id, .. } => Some(*id), _ => None }).collect();
        let here: FxHashMap<NodeId, NodeRow> = self.0.nodes(&NodeQuery { ids: Some(ids), ..Default::default() })?.into_iter().map(|n| (n.id, n)).collect();
        // Only build the whole-project lookup if something is missing.
        let lost = all.iter().any(|a| matches!(&a.target, Target::Symbol { id, .. } if !here.contains_key(id)));
        let rows = if lost { self.0.nodes(&NodeQuery { kind: Some(NodeKind::Symbol), ..Default::default() })? } else { vec![] };
        let mut look = Lookup { by_hash: Default::default(), by_name: Default::default() };
        for n in &rows { look.by_hash.entry(n.ast_hash).or_default().push(n); look.by_name.entry((&n.qname, &n.sub)).or_default().push(n); }
        all.into_iter().map(|a| {
            let gone = |a| ResolvedAnnotation { annotation: a, status: Freshness::Orphaned, path: None, line: None, symbol: None, span: None };
            Ok(match &a.target {
                Target::Repo => ResolvedAnnotation { status: Freshness::Fresh, path: None, line: None, symbol: None, span: None, annotation: a },
                Target::File { path } => {
                    if !self.0.has_file(path) { return Ok(gone(a)); }
                    let status = if self.file_hash(path)? == a.target_hash { Freshness::Fresh } else { Freshness::Stale };
                    ResolvedAnnotation { status, path: Some(path.clone()), line: Some(1), symbol: None, span: None, annotation: a }
                }
                Target::Range { path, start_line, end_line } => {
                    let Ok(src) = self.0.source(path) else { return Ok(gone(a)) };
                    let lines: Vec<&str> = src.lines().collect();
                    let n = (*end_line - *start_line + 1) as usize;
                    let at = |s: usize| lines.get(s..s + n).is_some_and(|w| text_hash(&w.join("\n")) == a.target_hash);
                    let here = *start_line as usize - 1;
                    let found = if at(here) { Some(here) } else { (0..lines.len()).filter(|s| at(*s)).min_by_key(|s| s.abs_diff(here)) };
                    let status = match found { Some(s) if s == here => Freshness::Fresh, Some(_) => Freshness::Moved, None => Freshness::Stale };
                    let line = found.map_or(*start_line, |s| s as u32 + 1).min(lines.len().max(1) as u32);
                    ResolvedAnnotation { status, path: Some(path.clone()), line: Some(line), symbol: None, span: None, annotation: a }
                }
                Target::Symbol { id, qname, kind, .. } => {
                    let (n, moved) = match here.get(id) {
                        Some(n) => (Some(n), false),
                        None => {
                            let kind_ok = |n: &&&NodeRow| n.sub == *kind;
                            let same: Vec<_> = look.by_hash.get(&a.target_hash).into_iter().flatten().filter(kind_ok).collect();
                            let last = qname.rsplit('.').next().unwrap_or(qname);
                            let n = if same.len() == 1 { Some(same[0]) } else { let v: Vec<_> = same.iter().filter(|n| n.name == last).collect(); if v.len() == 1 { Some(*v[0]) } else { None } };
                            // Moved and edited: a unique symbol of the same full name.
                            let n = n.or_else(|| look.by_name.get(&(qname.as_str(), kind.as_str())).filter(|v| v.len() == 1).map(|v| &v[0]));
                            (n.copied(), true)
                        }
                    };
                    let Some(n) = n else { return Ok(gone(a)) };
                    let status = if n.ast_hash != a.target_hash { Freshness::Stale } else if moved { Freshness::Moved } else { Freshness::Fresh };
                    ResolvedAnnotation { status, path: Some(n.path.clone()), line: Some(n.line), symbol: Some(n.id), span: Some(Span { start: n.start, end: n.end }), annotation: a }
                }
            })
        }).collect()
    }

    pub fn list(&self, f: &AnnotationFilter) -> Result<Vec<ResolvedAnnotation>> {
        let mut all = self.0.stores().annotations.load()?;
        all.retain(|a| f.kind.as_ref().is_none_or(|k| a.kind == *k) && f.author.as_ref().is_none_or(|x| a.author == *x));
        if all.is_empty() { return Ok(vec![]); }
        let mut v = self.locate(all)?;
        v.retain(|r| f.status.is_none_or(|s| r.status == s));
        if let Some(t) = f.target.as_deref().filter(|t| !t.is_empty()) {
            if t == "." { v.retain(|r| r.annotation.target == Target::Repo); }
            else {
                let p = parse_place(t);
                if self.0.has_file(&p.path) && p.column.is_none() {
                    v.retain(|r| r.path.as_deref() == Some(&p.path) && p.start.zip(p.end).is_none_or(|(a, b)| r.line.is_some_and(|l| a <= l && l <= b)));
                } else { let n = self.0.select(t)?; v.retain(|r| r.symbol == Some(n.id)); }
            }
        }
        v.sort_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)).then(a.annotation.id.cmp(&b.annotation.id)));
        Ok(v)
    }

    /// What to annotate next: symbols without a fresh annotation of `kind`,
    /// most central first. Asking again resumes where the last pass stopped.
    pub fn plan(&self, kind: &str, limit: usize) -> Result<(Vec<PlanItem>, usize)> {
        let have = self.list(&AnnotationFilter { kind: Some(kind.into()), ..Default::default() })?;
        let status: FxHashMap<NodeId, Freshness> = have.iter().filter_map(|r| Some((r.symbol?, r.status))).collect();
        let g = self.0.code_graph()?;
        let mut score: FxHashMap<NodeId, f64> = FxHashMap::default();
        let mut p = Params::default().0;
        p.insert("limit".into(), u64::MAX.into());
        if let Ok(Shape::Ranking { items, .. }) = self.0.analyze("centrality", &p).map(|r| r.shape) { score.extend(items.into_iter().filter_map(|i| Some((i.at.id?, i.value)))); }
        let mut v: Vec<PlanItem> = g.symbols().filter(|(_, n)| {
            let k = SymbolKind::parse(n.sub());
            k.is_some_and(|k| k.is_callable() || (k.is_type() && k != SymbolKind::Impl)) && n.end_line - n.line >= 2 && !matches!(status.get(&n.id), Some(Freshness::Fresh | Freshness::Moved)) && !n.attrs().contains("\"generated\":true")
        }).map(|(_, n)| PlanItem { score: score.get(&n.id).copied().unwrap_or(0.0), reason: if status.contains_key(&n.id) { "stale" } else { "missing" }.into(), symbol: n.into() }).collect();
        v.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.symbol.path.cmp(&b.symbol.path)).then(a.symbol.line.cmp(&b.symbol.line)));
        let total = v.len();
        v.truncate(limit);
        Ok((v, total))
    }
}
/// Lets search find annotations by their words.
pub struct Searched;
impl TextSource for Searched {
    fn kind(&self) -> NodeKind { NodeKind::Annotation }
    fn documents(&self, e: &Engine) -> Result<Vec<TextDoc>> { Ok(e.stores().annotations.load()?.iter().map(doc).collect()) }
    fn found(&self, e: &Engine, ids: &[NodeId]) -> Result<Vec<(NodeId, SymbolRef)>> {
        Ok(Annotations(e).list(&Default::default())?.into_iter().map(|a| (doc_id(&a.annotation.id), a)).filter(|x| ids.contains(&x.0)).map(|(id, a)| {
            let line = a.line.unwrap_or(0);
            (id, SymbolRef { id: a.symbol.unwrap_or(id), name: a.annotation.kind, qualified_name: a.annotation.id, kind: "annotation".into(), path: a.path.unwrap_or_default(), line, end_line: line, signature: String::new(), exported: false, doc: a.annotation.body })
        }).collect())
    }
}
fn doc(a: &Annotation) -> TextDoc {
    let name = match &a.target { Target::Symbol { qname, .. } => qname.as_str(), _ => "" };
    let data = a.data.as_ref().map(|d| d.to_string()).unwrap_or_default();
    TextDoc { id: doc_id(&a.id), kind: NodeKind::Annotation, path: String::new(), name: a.kind.clone(), body: format!("{} {} {}", a.body, name, data) }
}

/// Sorts by time of creation; unique across processes.
pub fn new_annotation_id() -> String {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let (t, n) = (now(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    format!("{:012x}{:08x}", t / 1_000_000, stable_hash_parts(&[&t.to_string(), &n.to_string(), &std::process::id().to_string()]) as u32)
}
