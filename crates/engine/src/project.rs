//! Turns facts into graph rows, and rows into minimal deltas.

use crate::resolve::{Found, Project, file_id};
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
    fn file_rows(&self, fi: u32, x: &FileFacts) -> FileRows {
        let f = &self.files[fi as usize];
        let mut nodes = Vec::with_capacity(1 + x.defs.len() + x.comments.len());
        let mut edges: Vec<EdgeRow> = Vec::new();
        let lines = x.lines();
        let views = |span: Option<&Span>| f.views.iter().filter(|v| span.is_none_or(|s| v.occurrences.iter().any(|o| o.is_definition && o.span == *s))).fold(1u32, |a, v| a | 1 << v.view as u32);
        let attrs = |m: serde_json::Map<String, serde_json::Value>| serde_json::Value::Object(m).to_string();
        let mut fa = serde_json::Map::new();
        fa.insert("lines".into(), lines.into());
        if x.generated { fa.insert("generated".into(), true.into()); }
        if x.parse_errors > 0 { fa.insert("parse_errors".into(), x.parse_errors.into()); }
        let whole: Vec<serde_json::Value> = f.views.iter().flat_map(|v| v.occurrences.iter().filter(|o| f.is_whole(v, o)).map(|o| v.monikers[o.moniker as usize].clone().into())).collect();
        if !whole.is_empty() { fa.insert("aliases".into(), whole.into()); }
        nodes.push(NodeRow {
            id: f.id, kind: NodeKind::File, name: f.path.rsplit('/').next().unwrap_or("").into(), qname: f.path.clone(), path: f.path.clone(), lang: x.lang.clone(),
            end: x.bytes, line: 1, end_line: lines.max(1), views: if f.facts.is_some() { views(None) } else { 0 }, attrs: attrs(fa), ..Default::default()
        });
        let shared: std::sync::Arc<str> = f.path.as_str().into();
        let edge = |src, dst, kind, span: Span, view, confidence, best, detail: String| EdgeRow { src, dst, kind, path: shared.clone(), start: span.start, end: span.end, line: x.line_of(span.start), view, confidence, best, detail };
        let mut docs: FxHashMap<u32, String> = FxHashMap::default();
        for c in x.comments.iter().filter(|c| c.placement == CommentPlacement::LeadingDoc) {
            if let Some(t) = c.target { let d = docs.entry(t).or_default(); if !d.is_empty() { d.push('\n') } d.push_str(&c.text); }
        }
        // Definition lookups by name range, for views.
        let at: FxHashMap<Span, u32> = x.defs.iter().enumerate().map(|(i, d)| (d.name_span, i as u32)).collect();
        for (i, d) in x.defs.iter().enumerate() {
            let mut a = serde_json::Map::new();
            for (k, v) in &d.metrics { a.insert(k.clone(), (*v).into()); }
            if x.generated { a.insert("generated".into(), true.into()); }
            let aliases: Vec<serde_json::Value> = f.views.iter().flat_map(|v| v.occurrences.iter().filter(|o| o.is_definition && o.span == d.name_span).map(|o| v.monikers[o.moniker as usize].clone().into())).collect();
            if !aliases.is_empty() { a.insert("aliases".into(), aliases.into()); }
            nodes.push(NodeRow {
                id: f.ids[i], kind: NodeKind::Symbol, sub: d.kind.as_str().into(), name: d.name.clone(), qname: x.qualified_name(i), path: f.path.clone(), lang: x.lang.clone(),
                signature: d.signature.clone(), text: docs.remove(&(i as u32)).unwrap_or_default(), start: d.span.start, end: d.span.end, name_start: d.name_span.start, name_end: d.name_span.end,
                line: x.line_of(d.span.start), end_line: x.line_of(d.span.end.max(1) - 1), exported: d.exported, public: d.public, ast_hash: d.ast_hash, shape_hash: d.shape_hash, views: views(Some(&d.name_span)), attrs: attrs(a),
            });
            let parent = d.parent.map_or(f.id, |p| f.ids[p as usize]);
            edges.push(edge(parent, f.ids[i], EdgeKind::Contains, d.span, ViewId::Syntax, Confidence::Exact, true, String::new()));
        }
        let mut dup: FxHashMap<&str, u32> = FxHashMap::default();
        let comment_id = NodeId::starting(&["comment", &f.path]);
        for c in &x.comments {
            let k = dup.entry(&c.text).or_default();
            let id = comment_id(&[&c.text, &k.to_string()]);
            *k += 1;
            let place = serde_json::to_value(c.placement).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
            let mut a = serde_json::Map::new();
            if !c.markers.is_empty() { a.insert("markers".into(), c.markers.clone().into()); }
            nodes.push(NodeRow { id, kind: NodeKind::Comment, sub: place, path: f.path.clone(), lang: x.lang.clone(), text: c.text.clone(), start: c.span.start, end: c.span.end, line: x.line_of(c.span.start), end_line: x.line_of(c.span.end.max(1) - 1), views: 1, attrs: attrs(a), ..Default::default() });
            edges.push(edge(f.id, id, EdgeKind::Contains, c.span, ViewId::Syntax, Confidence::Exact, true, String::new()));
            if let Some(t) = c.target { edges.push(edge(id, f.ids[t as usize], EdgeKind::Documents, c.span, ViewId::Syntax, Confidence::Exact, true, String::new())); }
        }

        // Which ranges more certain views speak for.
        let mut covered: FxHashMap<Span, ViewId> = FxHashMap::default();
        for v in &f.views { for o in &v.occurrences { let e = covered.entry(o.span).or_insert(v.view); *e = (*e).max(v.view); } }
        let kinds: FxHashMap<Span, (RefKind, u32)> = x.refs.iter().map(|r| (r.span, (r.kind, r.in_def))).collect();
        let owner = |i: u32| if i == NONE { f.id } else { f.ids[i as usize] };
        let kind_of = |k| match k {
            RefKind::Call => EdgeKind::Calls, RefKind::Type => EdgeKind::HasType, RefKind::Read => EdgeKind::References, RefKind::Write => EdgeKind::Writes,
            RefKind::Extends => EdgeKind::Extends, RefKind::Implements => EdgeKind::Implements,
        };
        // `impl Trait for Type`: the type implements it, not the impl block.
        let implementer = |k: RefKind, in_def: u32| {
            if k == RefKind::Implements && in_def != NONE && x.defs[in_def as usize].kind == SymbolKind::Impl {
                let d = &x.defs[in_def as usize];
                let r = RefFact { name: NONE, qualifier: NONE, span: d.name_span, kind: RefKind::Type, in_def: NONE };
                let hit = x.refs.iter().find(|q| x.name(q.name) == d.name && q.qualifier == NONE).map(|q| self.resolve_ref(fi, x, &RefFact { name: q.name, ..r })).map(|v| v.0)
                    .unwrap_or_else(|| self.lookup(fi, &d.name));
                if let Some(t) = hit.first() { return self.found_id(*t); }
            }
            // An embedded field extends its struct.
            if k == RefKind::Extends && in_def != NONE && x.defs[in_def as usize].kind.is_member() && let Some(p) = x.defs[in_def as usize].parent { return owner(p); }
            owner(in_def)
        };
        let mut used_targets: FxHashSet<u32> = FxHashSet::default();
        // Where a name stands behind a path.
        let behind: Option<FxHashSet<u32>> = (!self.modules_are_values(fi)).then(|| x.refs.iter().filter(|r| r.qualifier != NONE).map(|r| r.span.start).collect());
        let mut importing: Vec<Span> = if self.sees_through(fi) { x.imports.iter().map(|i| i.span).collect() } else { vec![] };
        importing.sort();
        for r in &x.refs {
            let (mut found, conf) = self.resolve_ref(fi, x, r);
            // A name on the way to what is imported: a module, or a type with parts.
            if importing[..importing.partition_point(|i| i.start <= r.span.start)].last().is_some_and(|i| i.contains(&r.span)) {
                found.retain(|t| match t { Found::Module(_) => true, Found::Def(f, d) => { let k = self.def(*f, *d).kind; k == SymbolKind::Module || k.is_type() } });
                for t in found { edges.push(edge(f.id, self.found_id(t), EdgeKind::References, r.span, ViewId::Syntax, conf, !covered.contains_key(&r.span), "import".into())); }
                continue;
            }
            // The name of a many-file package stands for no single file.
            if found.is_empty() || found.len() > 1 && matches!(found[0], Found::Module(_)) { continue; }
            if let (Some(b), Found::Module(_)) = (&behind, &found[0]) && !b.contains(&(r.span.end + "::".len() as u32)) { continue; }
            let src = implementer(r.kind, r.in_def);
            let best = !covered.contains_key(&r.span);
            for t in found {
                if let Found::Def(tf, _) = t { used_targets.insert(tf); }
                edges.push(edge(src, self.found_id(t), kind_of(r.kind), r.span, ViewId::Syntax, conf, best, String::new()));
            }
        }
        for (i, imp) in x.imports.iter().enumerate() {
            let mut names: Vec<&str> = imp.names.iter().map(|n| n.name.as_str()).filter(|n| *n != MACROS).collect();
            if self.sees_through(fi) {
                // A facade that only passes a name on is not what is needed.
                let mut from: std::collections::BTreeMap<u32, Vec<&str>> = Default::default();
                names.retain(|n| {
                    let found = if *n == "*" { vec![] } else { self.import_name(fi, i, n) };
                    for t in &found { let (Found::Def(tf, _) | Found::Module(tf)) = t; let v = from.entry(*tf).or_default(); if !v.contains(n) { v.push(n); } }
                    found.is_empty()
                });
                for (tf, v) in from { if tf != fi { edges.push(edge(f.id, self.files[tf as usize].id, EdgeKind::Imports, imp.span, ViewId::Syntax, Confidence::Scoped, true, format!("{}:{}", imp.mechanism.as_str(), v.join(",")))); } }
            }
            let through = names.is_empty() && !imp.names.is_empty();
            let detail = format!("{}:{}", imp.mechanism.as_str(), names.join(","));
            let all: &[ImportTarget] = if through { &[] } else { &f.targets[i] };
            // A package of many files: name only those actually used.
            let many = all.len() > 1 && all.iter().all(|t| matches!(t, ImportTarget::File(p) if self.file_index(p).is_some_and(|i| self.has_scope(i))));
            let mut any = false;
            for t in all {
                match t {
                    ImportTarget::File(_) | ImportTarget::Within { .. } => for ti in self.files_of(t) {
                        if ti == fi || many && !used_targets.contains(&ti) { continue; }
                        any = true;
                        edges.push(edge(f.id, self.files[ti as usize].id, EdgeKind::Imports, imp.span, ViewId::Syntax, Confidence::Scoped, true, detail.clone()));
                    }
                    ImportTarget::Package { manager, name } => edges.push(edge(f.id, package_id(manager, name), EdgeKind::Imports, imp.span, ViewId::Syntax, Confidence::Scoped, true, detail.clone())),
                }
            }
            if many && !any && let Some(ImportTarget::File(p)) = all.first() && self.file_index(p) != Some(fi) {
                edges.push(edge(f.id, file_id(p), EdgeKind::Imports, imp.span, ViewId::Syntax, Confidence::Scoped, true, detail));
            }
            // `use Kind::*`: all that is in an enum or an inline module.
            // `require` of a module that is one thing: that.
            if imp.names.iter().any(|n| n.name == "*") { for t in self.import_name(fi, i, "*") { if let Found::Def(..) = t { edges.push(edge(f.id, self.found_id(t), EdgeKind::References, imp.span, ViewId::Syntax, self.trust_import(fi, i, imp.in_def, t), f.views.is_empty(), "import".into())); } } }
            for (k, n) in imp.names.iter().enumerate().filter(|(_, n)| n.name != "*" && n.name != MACROS) {
                let site = x.import_site(i, k);
                for t in self.import_name(fi, i, &n.name) {
                    if matches!(t, Found::Def(..)) || self.modules_are_values(fi) && site != imp.span { edges.push(edge(f.id, self.found_id(t), EdgeKind::References, site, ViewId::Syntax, self.trust_import(fi, i, imp.in_def, t), f.views.is_empty(), "import".into())); }
                }
            }
        }
        for v in &f.views {
            let conf = if v.view == ViewId::Scip && !v.carried { Confidence::Exact } else { Confidence::Scoped };
            let info: FxHashMap<u32, &IndexedSymbol> = v.symbols.iter().map(|s| (s.moniker, s)).collect();
            for o in &v.occurrences {
                let mk = &v.monikers[o.moniker as usize];
                let Some(target) = self.moniker(mk) else { continue };
                if o.is_definition {
                    if !at.contains_key(&o.span) && !f.is_whole(v, o) && let Some(s) = info.get(&o.moniker) {
                        let id = NodeId::of(&["view-symbol", &f.path, mk]);
                        let mut a = serde_json::Map::new();
                        a.insert("aliases".into(), vec![mk.clone()].into());
                        nodes.push(NodeRow {
                            id, kind: NodeKind::Symbol, sub: s.kind.as_str().into(), name: s.name.clone(), qname: s.name.clone(), path: f.path.clone(), lang: x.lang.clone(), signature: s.signature.clone(), text: s.documentation.clone(),
                            start: o.span.start, end: o.span.end, name_start: o.span.start, name_end: o.span.end, line: x.line_of(o.span.start), end_line: x.line_of(o.span.end), views: 1 << v.view as u32, attrs: attrs(a), ..Default::default()
                        });
                        let p = innermost(&x.defs, &o.span).map_or(f.id, |d| f.ids[d as usize]);
                        edges.push(edge(p, id, EdgeKind::Contains, o.span, v.view, conf, true, String::new()));
                    }
                    if let Some(s) = info.get(&o.moniker) {
                        for m in &s.implements {
                            if let Some(t) = self.moniker(&v.monikers[*m as usize]).filter(|t| *t != target) { edges.push(edge(target, t, EdgeKind::Implements, o.span, v.view, conf, true, "relationship".into())); }
                        }
                    }
                    continue;
                }
                let (k, in_def) = kinds.get(&o.span).copied().unwrap_or_else(|| (o.kind, innermost(&x.defs, &o.span).unwrap_or(NONE)));
                let import = o.is_import || x.imports.iter().any(|i| i.span.contains(&o.span));
                let best = covered.get(&o.span) == Some(&v.view);
                edges.push(edge(if import { f.id } else { implementer(k, in_def) }, target, if import { EdgeKind::References } else { kind_of(k) }, o.span, v.view, conf, best, if import { "import".into() } else { String::new() }));
            }
        }
        let mut seen = FxHashSet::default();
        nodes.retain(|n| seen.insert(n.id));
        edges.sort_unstable();
        edges.dedup();
        FileRows { path: f.path.clone(), nodes, edges }
    }
}
