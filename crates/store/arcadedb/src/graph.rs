use crate::{Db, Server, parts};
use aperture_model::*;
use aperture_store_api::*;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::RwLock;

const SCHEMA: &[&str] = &[
    "CREATE VERTEX TYPE Node", "CREATE PROPERTY Node.id LONG", "CREATE PROPERTY Node.name STRING", "CREATE PROPERTY Node.path STRING",
    "CREATE INDEX ON Node (id) UNIQUE", "CREATE INDEX ON Node (name) NOTUNIQUE", "CREATE INDEX ON Node (path) NOTUNIQUE",
    // Every kind of edge is a Link, so one statement reaches all of a file's.
    "CREATE EDGE TYPE Link", "CREATE PROPERTY Link.path STRING", "CREATE INDEX ON Link (path) NOTUNIQUE",
    "CREATE EDGE TYPE CONTAINS EXTENDS Link", "CREATE EDGE TYPE DOCUMENTS EXTENDS Link", "CREATE EDGE TYPE REFERENCES EXTENDS Link", "CREATE EDGE TYPE CALLS EXTENDS Link", "CREATE EDGE TYPE WRITES EXTENDS Link",
    "CREATE EDGE TYPE EXTENDS EXTENDS Link", "CREATE EDGE TYPE IMPLEMENTS EXTENDS Link", "CREATE EDGE TYPE HAS_TYPE EXTENDS Link", "CREATE EDGE TYPE IMPORTS EXTENDS Link",
];

#[derive(Deserialize)]
struct N { id: i64, kind: u8, sub: String, name: String, qname: String, path: String, lang: String, signature: String, text: String, s: u32, e: u32, ns: u32, ne: u32, line: u32, eline: u32, exported: u8, ast: i64, shape: i64, views: u32, attrs: String }
const NODE: &str = "id,kind,sub,name,qname,path,lang,signature,text,s,e,ns,ne,line,eline,exported,ast,shape,views,attrs";
fn node(n: &NodeRow) -> Value {
    json!({ "id": n.id.0 as i64, "kind": n.kind as u8, "sub": n.sub, "name": n.name, "qname": n.qname, "path": n.path, "lang": n.lang, "signature": n.signature, "text": n.text, "s": n.start, "e": n.end, "ns": n.name_start, "ne": n.name_end,
        "line": n.line, "eline": n.end_line, "exported": n.exported as u8 | (n.public as u8) << 1, "ast": n.ast_hash as i64, "shape": n.shape_hash as i64, "views": n.views, "attrs": n.attrs })
}
impl From<N> for NodeRow {
    fn from(n: N) -> Self {
        NodeRow { id: NodeId(n.id as u64), kind: NodeKind::from_code(n.kind), sub: n.sub, name: n.name, qname: n.qname, path: n.path, lang: n.lang, signature: n.signature, text: n.text, start: n.s, end: n.e, name_start: n.ns, name_end: n.ne,
            line: n.line, end_line: n.eline, exported: n.exported & 1 != 0, public: n.exported & 2 != 0, ast_hash: n.ast as u64, shape_hash: n.shape as u64, views: n.views, attrs: n.attrs }
    }
}
#[derive(Deserialize)]
struct E { a: i64, b: i64, path: String, s: u32, e: u32, line: u32, view: u8, conf: u8, best: u8, detail: String }
const EDGE: &str = "path,s,e,line,view,conf,best,detail";
fn edge(e: &EdgeRow) -> Value { json!({ "path": &*e.path, "s": e.start, "e": e.end, "line": e.line, "view": e.view as u8, "conf": e.confidence as u8, "best": e.best as u8, "detail": e.detail }) }
fn row(kind: EdgeKind, e: E) -> EdgeRow {
    EdgeRow { src: NodeId(e.a as u64), dst: NodeId(e.b as u64), kind, path: e.path.into(), start: e.s, end: e.e, line: e.line, view: ViewId::from_code(e.view), confidence: Confidence::from_code(e.conf), best: e.best != 0, detail: e.detail }
}
/// Files asked about in one query.
const FILES: usize = 200;
fn ids(v: &[NodeId]) -> Vec<i64> { v.iter().map(|i| i.0 as i64).collect::<FxHashSet<_>>().into_iter().collect() }

pub struct ArcadeGraph { db: Db, /// Emptying replaces the database, so nobody may be reading it.
    turn: RwLock<()> }
impl ArcadeGraph {
    pub fn open(server: &Server, name: &str, new: bool) -> Result<Self> { Ok(ArcadeGraph { db: Db::open(server, format!("{name}_graph"), SCHEMA, new)?, turn: RwLock::new(()) }) }
    fn scan(&self, kinds: &[EdgeKind], filter: &str, params: Value) -> Result<Vec<EdgeRow>> {
        let mut out = vec![];
        for k in kinds { self.db.all(&format!("@out.id AS a, @in.id AS b, {EDGE}"), k.as_str(), filter, &params, |e: E| out.push(row(*k, e)))?; }
        Ok(out)
    }
}

fn with(mut v: Value, extra: Value) -> Value { v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone()); v }

impl GraphStore for ArcadeGraph {
    fn capabilities(&self) -> GraphCapabilities { GraphCapabilities { name: "arcadedb", persistent: true, remote: true, raw_dialect: Some("cypher"), at_hand: false } }
    fn fill(&self, files: &mut dyn Iterator<Item = Batch>) -> Result<()> {
        let files: Vec<Batch> = files.collect();
        let (nodes, edges) = rows_of(&files);
        let _turn = self.turn.write().unwrap();
        self.db.reset()?;
        if nodes.is_empty() { return Ok(()); }
        self.db.batches(nodes.iter().map(|n| with(node(n), json!({ "@type": "vertex", "@class": "Node" }))))?;
        #[derive(Deserialize)] struct At { r: String, id: i64 }
        let mut at: FxHashMap<i64, String> = FxHashMap::default();
        self.db.all("@rid AS r, id", "Node", "", &json!({}), |a: At| { at.insert(a.id, a.r); })?;
        self.db.batches(edges.iter().filter_map(|e| Some(with(edge(e), json!({ "@type": "edge", "@class": e.kind.as_str(), "@from": at.get(&(e.src.0 as i64))?, "@to": at.get(&(e.dst.0 as i64))? })))))
    }
    fn apply(&self, d: &GraphDelta) -> Result<()> {
        if d.is_empty() { return Ok(()); }
        let _turn = self.turn.write().unwrap();
        self.db.transaction(|t| {
            let run = |l: &str, q: &str, p: Value| self.db.run(Some(t), l, q, p);
            for v in d.remove_nodes.chunks(self.db.most().0) { run("sql", "DELETE FROM Node WHERE id IN :ids", json!({ "ids": ids(v) }))?; }
            for v in d.replace_edges_of.chunks(self.db.most().0) { run("sql", "DELETE FROM Link WHERE path IN :paths", json!({ "paths": v }))?; }
            parts(self.db.most(), d.upsert_nodes.iter().map(node), |v| run("opencypher", "UNWIND $rows AS r MERGE (n:Node {id: r.id}) SET n = r", json!({ "rows": v })))?;
            for k in EdgeKind::ALL {
                let of = d.add_edges.iter().filter(|e| e.kind == k).map(|e| json!({ "a": e.src.0 as i64, "b": e.dst.0 as i64, "p": edge(e) }));
                parts(self.db.most(), of, |v| run("opencypher", &format!("UNWIND $rows AS r MATCH (a:Node {{id: r.a}}), (b:Node {{id: r.b}}) CREATE (a)-[l:{}]->(b) SET l = r.p", k.as_str()), json!({ "rows": v })))?;
            }
            Ok(())
        })
    }
    fn nodes(&self, q: &NodeQuery) -> Result<Vec<NodeRow>> {
        if q.ids.as_ref().is_some_and(|v| v.is_empty()) || q.paths.as_ref().is_some_and(|v| v.is_empty()) || q.limit == Some(0) { return Ok(vec![]); }
        // Long lists in parts, so that no answer is too large for the server.
        if q.limit.is_none() {
            if let Some(v) = q.ids.as_ref().filter(|v| v.len() > self.db.most().0) {
                let mut all: Vec<NodeId> = v.clone();
                all.sort_unstable();
                all.dedup();
                if all.len() > self.db.most().0 { return Ok(all.chunks(self.db.most().0).map(|c| self.nodes(&NodeQuery { ids: Some(c.into()), ..q.clone() })).collect::<Result<Vec<_>>>()?.concat()); }
            }
            if let Some(v) = q.paths.as_ref().filter(|v| v.len() > FILES) {
                let mut all = v.clone();
                all.sort_unstable();
                all.dedup();
                if all.len() > FILES { return Ok(all.chunks(FILES).map(|c| self.nodes(&NodeQuery { paths: Some(c.into()), ..q.clone() })).collect::<Result<Vec<_>>>()?.concat()); }
            }
        }
        let _turn = self.turn.read().unwrap();
        let (mut w, mut p) = (vec![], serde_json::Map::new());
        if let Some(v) = &q.ids { w.push("id IN :ids".to_string()); p.insert("ids".into(), json!(ids(v))); }
        if let Some(k) = q.kind { w.push(format!("kind = {}", k as u8)); }
        if let Some(n) = &q.name { w.push("name = :name".into()); p.insert("name".into(), json!(n)); }
        if let Some(n) = &q.contains { w.push("qname.toLowerCase().indexOf(:part) > -1".into()); p.insert("part".into(), json!(n)); }
        if let Some(v) = &q.paths { w.push("path IN :paths".into()); p.insert("paths".into(), json!(v)); }
        if q.ids.is_none() && q.name.is_none() && q.paths.is_none() && q.limit.is_none() {
            let mut out = vec![];
            self.db.all(NODE, "Node", &w.iter().map(|w| format!(" AND {w}")).collect::<String>(), &p.into(), |n: N| out.push(n.into()))?;
            return Ok(out);
        }
        let w = if w.is_empty() { String::new() } else { format!(" WHERE {}", w.join(" AND ")) };
        let l = q.limit.map_or(String::new(), |l| format!(" LIMIT {l}"));
        Ok(self.db.rows::<N>("sql", &format!("SELECT {NODE} FROM Node{w}{l}"), p.into())?.into_iter().map(NodeRow::from).collect())
    }
    fn edges(&self, q: &EdgeQuery) -> Result<Vec<EdgeRow>> {
        if q.of.is_empty() { return Ok(vec![]); }
        let _turn = self.turn.read().unwrap();
        let kinds: &[EdgeKind] = if q.kinds.is_empty() { &EdgeKind::ALL } else { &q.kinds };
        let of: FxHashSet<NodeId> = q.of.iter().copied().collect();
        let best = if q.best_only { " AND best = 1" } else { "" };
        // For many nodes one pass over the edges is cheaper.
        if of.len() > 5_000 { let mut v = self.scan(kinds, best, json!({}))?; v.retain(|e| of.contains(match q.direction { Direction::Out => &e.src, Direction::In => &e.dst })); return Ok(v); }
        let (list, mut out) = (ids(&q.of), vec![]);
        let cols = EDGE.split(',').map(|c| format!("r.{c} AS {c}")).collect::<Vec<_>>().join(", ");
        let best = if q.best_only { " WHERE r.best = 1" } else { "" };
        for k in kinds {
            let m = match q.direction { Direction::Out => format!("MATCH (a:Node {{id: i}})-[r:{}]->(b:Node)", k.as_str()), Direction::In => format!("MATCH (b:Node {{id: i}})<-[r:{}]-(a:Node)", k.as_str()) };
            out.extend(self.db.rows::<E>("opencypher", &format!("UNWIND $ids AS i {m}{best} RETURN a.id AS a, b.id AS b, {cols}"), json!({ "ids": list }))?.into_iter().map(|e| row(*k, e)));
        }
        Ok(out)
    }
    fn edges_of_file(&self, path: &str) -> Result<Vec<EdgeRow>> { let _turn = self.turn.read().unwrap(); let mut out = vec![];
        for k in EdgeKind::ALL { out.extend(self.db.rows::<E>("sql", &format!("SELECT @out.id AS a, @in.id AS b, {EDGE} FROM {} WHERE path = :path", k.as_str()), json!({ "path": path }))?.into_iter().map(|e| row(k, e))); }
        Ok(out) }
    fn all_edges(&self) -> Result<Vec<EdgeRow>> { let _turn = self.turn.read().unwrap(); self.scan(&EdgeKind::ALL, "", json!({})) }
    fn clear(&self) -> Result<()> { let _turn = self.turn.write().unwrap(); self.db.reset() }
    fn raw(&self, query: &str) -> Result<(Vec<String>, Vec<Vec<Value>>)> {
        let _turn = self.turn.read().unwrap();
        let v: Vec<serde_json::Map<String, Value>> = self.db.rows("opencypher", query, json!({}))?;
        let mut names: Vec<String> = vec![];
        for r in &v { for k in r.keys() { if !names.contains(k) { names.push(k.clone()); } } }
        let rows = v.into_iter().map(|mut r| names.iter().map(|n| r.remove(n).unwrap_or_default()).collect()).collect();
        Ok((names, rows))
    }
}
