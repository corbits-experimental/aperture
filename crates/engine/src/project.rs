//! Turns facts into graph rows, and rows into minimal deltas.

use crate::resolve::{File, Found, Project, file_id};
use crate::Engine;
use aperture_model::*;
use aperture_module_api::ImportTarget;
use aperture_store_api::*;
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};


/// Changes to the graph, and to the text index (removals, documents).
pub(crate) type Delta = (GraphDelta, Vec<NodeId>, Vec<TextDoc>);
/// What turns the old rows into the new ones.
pub(crate) fn diff(before: &Project, after: &Project, old: Vec<FileRows>, new: &[FileRows], removed: &[String]) -> Delta {
    let mut d = GraphDelta::default();
    let mut ta = Vec::new();
    let mut old: FxHashMap<String, FileRows> = old.into_iter().map(|r| (r.path.clone(), r)).collect();
    for r in removed.iter().filter_map(|r| old.remove(r)) {
        d.remove_nodes.extend(r.nodes.iter().map(|n| n.id));
        d.replace_edges_of.push(r.path);
    }
    let (was, now) = (before.package_nodes(), after.package_nodes());
    let (a, b): (FxHashSet<NodeId>, FxHashSet<NodeId>) = (was.iter().map(|n| n.id).collect(), now.iter().map(|n| n.id).collect());
    d.remove_nodes.extend(a.difference(&b));
    for n in now.into_iter().filter(|n| !a.contains(&n.id)) { ta.extend(text_doc(&n)); d.upsert_nodes.push(n); }
    for r in new {
        let o = old.remove(&r.path).unwrap_or_else(|| FileRows { path: r.path.clone(), nodes: vec![], edges: vec![] });
        let ids: FxHashSet<NodeId> = r.nodes.iter().map(|n| n.id).collect();
        d.remove_nodes.extend(o.nodes.iter().map(|n| n.id).filter(|i| !ids.contains(i)));
        let had: FxHashMap<NodeId, &NodeRow> = o.nodes.iter().map(|n| (n.id, n)).collect();
        for n in &r.nodes {
            match had.get(&n.id) {
                Some(x) if *x == n => {}
                x => {
                    if x.is_none_or(|x| (&x.name, &x.signature, &x.text) != (&n.name, &n.signature, &n.text)) { ta.extend(text_doc(n)); }
                    d.upsert_nodes.push(n.clone());
                }
            }
        }
        if o.edges != r.edges {
            d.replace_edges_of.push(r.path.clone());
            d.add_edges.extend(r.edges.iter().cloned());
        }
    }
    let tr = d.remove_nodes.clone();
    (d, tr, ta)
}

pub(crate) fn text_doc(n: &NodeRow) -> Option<TextDoc> {
    let (name, body) = match n.kind {
        NodeKind::Symbol if n.sub == "impl" => return None,
        NodeKind::Symbol => (n.name.clone(), format!("{} {} {}", n.qname, n.signature, n.text)),
        NodeKind::Comment => (String::new(), n.text.clone()),
        NodeKind::File => (n.path.clone(), String::new()),
        NodeKind::Package => (n.name.clone(), String::new()),
        NodeKind::Annotation => return None,
    };
    Some(TextDoc { id: n.id, kind: n.kind, path: n.path.clone(), name, body })
}
fn package_id(manager: &str, name: &str) -> NodeId { NodeId::of(&["package", manager, name]) }

impl Project {
    pub(crate) fn package_nodes(&self) -> Vec<NodeRow> {
        let set: std::collections::BTreeSet<(&str, &str)> = self.files.iter().flat_map(|f| f.targets.iter().flatten()).filter_map(|t| match t {
            ImportTarget::Package { manager, name } => Some((manager.as_str(), name.as_str())), _ => None,
        }).collect();
        set.into_iter().map(|(m, n)| NodeRow { id: package_id(m, n), kind: NodeKind::Package, sub: m.into(), name: n.into(), qname: format!("{m}:{n}"), attrs: "{}".into(), ..Default::default() }).collect()
    }
    pub(crate) fn rows(&self, e: &Engine, which: &[usize]) -> Result<Vec<FileRows>> {
        let of = |i: &usize| { let f = &self.files[*i]; f.facts.as_ref().and(f.key).map(|extractor| FactKey { blob: f.blob, extractor }) };
        let mut facts = e.facts(&which.iter().filter_map(of).collect::<Vec<_>>())?.into_iter();
        let with = which.iter().map(|i| Ok((*i as u32, match of(i) {
            Some(_) => facts.next().flatten().ok_or_else(|| Error::backend("facts", format!("those of {} are gone; run `index --rebuild`", self.files[*i].path)))?,
            None => Default::default(),
        }))).collect::<Result<Vec<_>>>()?;
        Ok(with.into_par_iter().map(|(i, x)| self.file_rows(i, &x)).collect())
    }
    fn file_rows(&self, i: u32, x: &FileFacts) -> FileRows {
        let f = &self.files[i as usize];
        // Which ranges more certain views speak for.
        let mut covered: FxHashMap<Span, ViewId> = FxHashMap::default();
        for v in &f.views { for o in &v.occurrences { let e = covered.entry(o.span).or_insert(v.view); *e = (*e).max(v.view); } }
        let mut w = Rows { p: self, i, f, x, shared: f.path.as_str().into(), covered, nodes: Vec::with_capacity(1 + x.defs.len() + x.comments.len()), edges: vec![] };
        w.file();
        w.definitions();
        w.comments();
        let used = w.uses();
        for (i, imp) in x.imports.iter().enumerate() { w.import(i, imp, &used); }
        for v in &f.views { w.view(v); }
        let mut seen = FxHashSet::default();
        w.nodes.retain(|n| seen.insert(n.id));
        w.edges.sort_unstable();
        w.edges.dedup();
        FileRows { path: f.path.clone(), nodes: w.nodes, edges: w.edges }
    }
}

type Json = serde_json::Map<String, serde_json::Value>;
fn attrs(m: Json) -> String { serde_json::Value::Object(m).to_string() }
fn kind_of(k: RefKind) -> EdgeKind {
    match k {
        RefKind::Call => EdgeKind::Calls, RefKind::Type => EdgeKind::HasType, RefKind::Read => EdgeKind::References, RefKind::Write => EdgeKind::Writes,
        RefKind::Extends => EdgeKind::Extends, RefKind::Implements => EdgeKind::Implements,
    }
}
/// The rows of one file as they are written.
struct Rows<'a> { p: &'a Project, i: u32, f: &'a File, x: &'a FileFacts, shared: std::sync::Arc<str>, covered: FxHashMap<Span, ViewId>, nodes: Vec<NodeRow>, edges: Vec<EdgeRow> }
impl Rows<'_> {
    fn edge(&mut self, src: NodeId, dst: NodeId, kind: EdgeKind, span: Span, detail: impl Into<String>, (view, confidence, best): (ViewId, Confidence, bool)) {
        self.edges.push(EdgeRow { src, dst, kind, path: self.shared.clone(), start: span.start, end: span.end, line: self.x.line_of(span.start), view, confidence, best, detail: detail.into() });
    }
    /// The views that see the file, or define what is here.
    fn views(&self, span: Option<&Span>) -> u32 { self.f.views.iter().filter(|v| span.is_none_or(|s| v.occurrences.iter().any(|o| o.is_definition && o.span == *s))).fold(1, |a, v| a | 1 << v.view as u32) }
    /// What views call that which fits.
    fn aliases(&self, a: &mut Json, fits: impl Fn(&IndexedFacts, &IndexedOccurrence) -> bool) {
        let v: Vec<serde_json::Value> = self.f.views.iter().flat_map(|v| v.occurrences.iter().filter(|o| fits(v, o)).map(|o| v.monikers[o.moniker as usize].clone().into())).collect();
        if !v.is_empty() { a.insert("aliases".into(), v.into()); }
    }
    fn file(&mut self) {
        let (f, x, lines) = (self.f, self.x, self.x.lines());
        let mut a = Json::new();
        a.insert("lines".into(), lines.into());
        if x.generated { a.insert("generated".into(), true.into()); }
        if x.parse_errors > 0 { a.insert("parse_errors".into(), x.parse_errors.into()); }
        self.aliases(&mut a, |v, o| f.is_whole(v, o));
        self.nodes.push(NodeRow {
            id: f.id, kind: NodeKind::File, name: f.path.rsplit('/').next().unwrap_or("").into(), qname: f.path.clone(), path: f.path.clone(), lang: x.lang.clone(),
            end: x.bytes, line: 1, end_line: lines.max(1), views: if f.facts.is_some() { self.views(None) } else { 0 }, attrs: attrs(a), ..Default::default()
        });
    }
    fn definitions(&mut self) {
        let (f, x) = (self.f, self.x);
        let mut docs: FxHashMap<u32, String> = FxHashMap::default();
        for c in x.comments.iter().filter(|c| c.placement == CommentPlacement::LeadingDoc) {
            if let Some(t) = c.target { let d = docs.entry(t).or_default(); if !d.is_empty() { d.push('\n') } d.push_str(&c.text); }
        }
        for (i, d) in x.defs.iter().enumerate() {
            let mut a = Json::new();
            for (k, v) in &d.metrics { a.insert(k.clone(), (*v).into()); }
            if x.generated { a.insert("generated".into(), true.into()); }
            self.aliases(&mut a, |_, o| o.is_definition && o.span == d.name_span);
            self.nodes.push(NodeRow {
                id: f.ids[i], kind: NodeKind::Symbol, sub: d.kind.as_str().into(), name: d.name.clone(), qname: x.qualified_name(i), path: f.path.clone(), lang: x.lang.clone(),
                signature: d.signature.clone(), text: docs.remove(&(i as u32)).unwrap_or_default(), start: d.span.start, end: d.span.end, name_start: d.name_span.start, name_end: d.name_span.end,
                line: x.line_of(d.span.start), end_line: x.line_of(d.span.end.max(1) - 1), exported: d.exported, public: d.public, ast_hash: d.ast_hash, shape_hash: d.shape_hash, views: self.views(Some(&d.name_span)), attrs: attrs(a),
            });
            self.edge(d.parent.map_or(f.id, |p| f.ids[p as usize]), f.ids[i], EdgeKind::Contains, d.span, "", (ViewId::Syntax, Confidence::Exact, true));
        }
    }
    fn comments(&mut self) {
        let (f, x) = (self.f, self.x);
        let mut dup: FxHashMap<&str, u32> = FxHashMap::default();
        let comment_id = NodeId::starting(&["comment", &f.path]);
        for c in &x.comments {
            let k = dup.entry(&c.text).or_default();
            let id = comment_id(&[&c.text, &k.to_string()]);
            *k += 1;
            let place = serde_json::to_value(c.placement).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
            let mut a = Json::new();
            if !c.markers.is_empty() { a.insert("markers".into(), c.markers.clone().into()); }
            self.nodes.push(NodeRow { id, kind: NodeKind::Comment, sub: place, path: f.path.clone(), lang: x.lang.clone(), text: c.text.clone(), start: c.span.start, end: c.span.end, line: x.line_of(c.span.start), end_line: x.line_of(c.span.end.max(1) - 1), views: 1, attrs: attrs(a), ..Default::default() });
            self.edge(f.id, id, EdgeKind::Contains, c.span, "", (ViewId::Syntax, Confidence::Exact, true));
            if let Some(t) = c.target { self.edge(id, f.ids[t as usize], EdgeKind::Documents, c.span, "", (ViewId::Syntax, Confidence::Exact, true)); }
        }
    }
    fn owner(&self, i: u32) -> NodeId { if i == NONE { self.f.id } else { self.f.ids[i as usize] } }
    /// What uses something from in `in_def`. `impl Trait for Type`: the type
    /// implements it, not the impl block.
    fn user(&self, k: RefKind, in_def: u32) -> NodeId {
        let x = self.x;
        let Some(d) = x.defs.get(in_def as usize) else { return self.f.id };
        if k == RefKind::Implements && d.kind == SymbolKind::Impl {
            let r = RefFact { name: NONE, qualifier: NONE, span: d.name_span, kind: RefKind::Type, in_def: NONE };
            let hit = x.refs.iter().find(|q| x.name(q.name) == d.name && q.qualifier == NONE).map(|q| self.p.resolve_ref(self.i, x, &RefFact { name: q.name, ..r })).map(|v| v.0)
                .unwrap_or_else(|| self.p.lookup(self.i, &d.name));
            if let Some(t) = hit.first() { return self.p.found_id(*t); }
        }
        // An embedded field extends its struct.
        if k == RefKind::Extends && d.kind.is_member() && let Some(p) = d.parent { return self.owner(p); }
        self.owner(in_def)
    }
    /// Gives back the files whose definitions are used.
    fn uses(&mut self) -> FxHashSet<u32> {
        let (p, x) = (self.p, self.x);
        let mut used: FxHashSet<u32> = FxHashSet::default();
        // Where a name stands behind a path.
        let behind: Option<FxHashSet<u32>> = (!p.semantics(self.i).modules_are_values).then(|| x.refs.iter().filter(|r| r.qualifier != NONE).map(|r| r.span.start).collect());
        let mut importing: Vec<Span> = if p.semantics(self.i).sees_through { x.imports.iter().map(|i| i.span).collect() } else { vec![] };
        importing.sort();
        for r in &x.refs {
            let (mut found, conf) = p.resolve_ref(self.i, x, r);
            let how = (ViewId::Syntax, conf, !self.covered.contains_key(&r.span));
            // A name on the way to what is imported: a module, or a type with parts.
            if importing[..importing.partition_point(|i| i.start <= r.span.start)].last().is_some_and(|i| i.contains(&r.span)) {
                found.retain(|t| match t { Found::Module(_) => true, Found::Def(f, d) => { let k = p.def(*f, *d).kind; k == SymbolKind::Module || k.is_type() } });
                for t in found { self.edge(self.f.id, p.found_id(t), EdgeKind::References, r.span, "import", how); }
                continue;
            }
            // The name of a many-file package stands for no single file.
            if found.is_empty() || found.len() > 1 && matches!(found[0], Found::Module(_)) { continue; }
            if let (Some(b), Found::Module(_)) = (&behind, &found[0]) && !b.contains(&(r.span.end + "::".len() as u32)) { continue; }
            let src = self.user(r.kind, r.in_def);
            for t in found {
                if let Found::Def(tf, _) = t { used.insert(tf); }
                self.edge(src, p.found_id(t), kind_of(r.kind), r.span, "", how);
            }
        }
        used
    }
    /// Of `used` files something is used here.
    fn import(&mut self, i: usize, imp: &ImportFact, used: &FxHashSet<u32>) {
        const HOW: (ViewId, Confidence, bool) = (ViewId::Syntax, Confidence::Scoped, true);
        let (p, f, me) = (self.p, self.f, self.i);
        let mut names: Vec<&str> = imp.names.iter().map(|n| n.name.as_str()).filter(|n| *n != MACROS).collect();
        let detail = |names: &[&str]| format!("{}:{}", imp.mechanism.as_str(), names.join(","));
        if p.semantics(me).sees_through {
            // A facade that only passes a name on is not what is needed.
            let mut from: std::collections::BTreeMap<u32, Vec<&str>> = Default::default();
            names.retain(|n| {
                let found = if *n == "*" { vec![] } else { p.import_name(me, i, n) };
                for t in &found { let (Found::Def(tf, _) | Found::Module(tf)) = t; let v = from.entry(*tf).or_default(); if !v.contains(n) { v.push(n); } }
                found.is_empty()
            });
            for (tf, v) in from { if tf != me { self.edge(f.id, p.files[tf as usize].id, EdgeKind::Imports, imp.span, detail(&v), HOW); } }
        }
        let through = names.is_empty() && !imp.names.is_empty();
        let all: &[ImportTarget] = if through { &[] } else { &f.targets[i] };
        let detail = detail(&names);
        // A package of many files: name only those actually used.
        let many = all.len() > 1 && all.iter().all(|t| matches!(t, ImportTarget::File(t) if p.file_index(t).is_some_and(|i| p.has_scope(i))));
        let mut to: Vec<NodeId> = vec![];
        for t in all {
            match t {
                ImportTarget::Package { manager, name } => to.push(package_id(manager, name)),
                _ => to.extend(p.files_of(t).into_iter().filter(|t| *t != me && (!many || used.contains(t))).map(|t| p.files[t as usize].id)),
            }
        }
        if many && to.is_empty() && let Some(ImportTarget::File(t)) = all.first() && p.file_index(t) != Some(me) { to.push(file_id(t)); }
        for t in to { self.edge(f.id, t, EdgeKind::Imports, imp.span, detail.clone(), HOW); }
        self.imported(i, imp);
    }
    /// The definitions that an import brings in.
    fn imported(&mut self, i: usize, imp: &ImportFact) {
        let (p, me) = (self.p, self.i);
        let mut found: Vec<(Found, Span)> = vec![];
        // `use Kind::*`: all that is in an enum or an inline module.
        // `require` of a module that is one thing: that.
        if imp.names.iter().any(|n| n.name == "*") { found.extend(p.import_name(me, i, "*").into_iter().filter(|t| matches!(t, Found::Def(..))).map(|t| (t, imp.span))); }
        for (k, n) in imp.names.iter().enumerate().filter(|(_, n)| n.name != "*" && n.name != MACROS) {
            let site = self.x.import_site(i, k);
            let modules = p.semantics(me).modules_are_values && site != imp.span;
            found.extend(p.import_name(me, i, &n.name).into_iter().filter(|t| modules || matches!(t, Found::Def(..))).map(|t| (t, site)));
        }
        for (t, site) in found { self.edge(self.f.id, p.found_id(t), EdgeKind::References, site, "import", (ViewId::Syntax, p.trust_import(me, i, imp.in_def, t), self.f.views.is_empty())); }
    }
    /// What a precise index says.
    fn view(&mut self, v: &IndexedFacts) {
        let (p, f, x) = (self.p, self.f, self.x);
        let conf = if v.view == ViewId::Scip && !v.carried { Confidence::Exact } else { Confidence::Scoped };
        let info: FxHashMap<u32, &IndexedSymbol> = v.symbols.iter().map(|s| (s.moniker, s)).collect();
        // Definitions and uses that are known without it.
        let known: FxHashSet<Span> = x.defs.iter().map(|d| d.name_span).collect();
        let kinds: FxHashMap<Span, (RefKind, u32)> = x.refs.iter().map(|r| (r.span, (r.kind, r.in_def))).collect();
        for o in &v.occurrences {
            let mk = &v.monikers[o.moniker as usize];
            let Some(target) = p.moniker(mk) else { continue };
            if o.is_definition {
                let Some(s) = info.get(&o.moniker) else { continue };
                if !known.contains(&o.span) && !f.is_whole(v, o) { self.unseen(v.view, conf, mk, s, o.span); }
                for m in &s.implements {
                    if let Some(t) = p.moniker(&v.monikers[*m as usize]).filter(|t| *t != target) { self.edge(target, t, EdgeKind::Implements, o.span, "relationship", (v.view, conf, true)); }
                }
                continue;
            }
            let how = (v.view, conf, self.covered.get(&o.span) == Some(&v.view));
            if o.is_import || x.imports.iter().any(|i| i.span.contains(&o.span)) { self.edge(f.id, target, EdgeKind::References, o.span, "import", how); continue; }
            let (k, in_def) = kinds.get(&o.span).copied().unwrap_or_else(|| (o.kind, innermost(&x.defs, &o.span).unwrap_or(NONE)));
            self.edge(self.user(k, in_def), target, kind_of(k), o.span, "", how);
        }
    }
    /// A definition that only a precise index knows.
    fn unseen(&mut self, view: ViewId, conf: Confidence, moniker: &str, s: &IndexedSymbol, at: Span) {
        let (f, x) = (self.f, self.x);
        let id = NodeId::of(&["view-symbol", &f.path, moniker]);
        let mut a = Json::new();
        a.insert("aliases".into(), vec![moniker.to_string()].into());
        self.nodes.push(NodeRow {
            id, kind: NodeKind::Symbol, sub: s.kind.as_str().into(), name: s.name.clone(), qname: s.name.clone(), path: f.path.clone(), lang: x.lang.clone(), signature: s.signature.clone(), text: s.documentation.clone(),
            start: at.start, end: at.end, name_start: at.start, name_end: at.end, line: x.line_of(at.start), end_line: x.line_of(at.end), views: 1 << view as u32, attrs: attrs(a), ..Default::default()
        });
        let p = innermost(&x.defs, &at).map_or(f.id, |d| f.ids[d as usize]);
        self.edge(p, id, EdgeKind::Contains, at, "", (view, conf, true));
    }
}
