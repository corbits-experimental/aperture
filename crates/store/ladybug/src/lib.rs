//! Code graph on Ladybug.
//!
//! One node table and one relationship table per edge kind. A bulk load builds
//! a new database file and switches to it when complete, so a crash leaves the
//! previous one intact.

mod bulk;

use aperture_model::*;
use aperture_store_api::*;
use arrow::array::*;
use arrow::datatypes::{DataType, Field, Schema};
use arrow::record_batch::RecordBatch;
use lbug::{Connection, Database, LogicalType, SystemConfig, Value};
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock, Mutex};

fn err(e: impl std::fmt::Display) -> Error {
    Error::backend("ladybug", e)
}

const NODE: &[(&str, &str)] = &[
    ("id", "INT64"), ("kind", "INT64"), ("sub", "STRING"), ("name", "STRING"), ("qname", "STRING"), ("path", "STRING"),
    ("lang", "STRING"), ("signature", "STRING"), ("text", "STRING"), ("s", "INT64"), ("e", "INT64"), ("ns", "INT64"),
    ("ne", "INT64"), ("line", "INT64"), ("eline", "INT64"), ("exported", "INT64"), ("ast", "INT64"), ("shape", "INT64"),
    ("views", "INT64"), ("attrs", "STRING"),
];
const EDGE: &[(&str, &str)] = &[
    ("path", "STRING"), ("s", "INT64"), ("e", "INT64"), ("line", "INT64"), ("view", "INT64"), ("conf", "INT64"),
    ("best", "INT64"), ("detail", "STRING"),
];

pub struct LadybugGraph { dir: PathBuf, state: RwLock<State>, buffer: u64, /// Reads of a whole table take turns: two large ones together can
    /// need more than the buffer pool.
    wide: Mutex<()> }
struct State { db: Database, file: String }

impl LadybugGraph {
    pub fn open(dir: &Path, limits: &Limits) -> Result<Self> {
        let buffer = limits.share(100).max(64 << 20) as u64;
        std::fs::create_dir_all(dir)?;
        let file = match std::fs::read(dir.join("CURRENT")) {
            // Starting empty instead would look like a project without code.
            Ok(b) => String::from_utf8(b).ok().map(|s| s.trim().to_string()).filter(|f| f.starts_with("graph-") && dir.join(f).exists()).ok_or_else(|| err("CURRENT names no database"))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => "graph-0.lbdb".into(),
            Err(e) => return Err(e.into()),
        };
        let state = open_file(dir, &file, buffer)?;
        let me = LadybugGraph { dir: dir.into(), state: RwLock::new(state), buffer, wide: Mutex::new(()) };
        std::fs::write(dir.join("CURRENT"), &file)?;
        me.sweep(&file);
        Ok(me)
    }
    /// Remove database files left by earlier generations or interrupted loads.
    fn sweep(&self, keep: &str) {
        for f in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let n = f.file_name().to_string_lossy().into_owned();
            if n.starts_with("graph-") && !n.starts_with(keep) {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
    fn with<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let s = self.state.read().unwrap();
        f(&Connection::new(&s.db).map_err(err)?)
    }
}
fn open_file(dir: &Path, file: &str, buffer: u64) -> Result<State> {
    let cfg = SystemConfig::default().buffer_pool_size(buffer);
    let db = Database::new(dir.join(file), cfg).map_err(err)?;
    {
        let c = Connection::new(&db).map_err(err)?;
        let cols = |cs: &[(&str, &str)]| cs.iter().map(|(n, t)| format!("{n} {t}")).collect::<Vec<_>>().join(", ");
        // One transaction, so one sync instead of one for each table.
        c.query("BEGIN TRANSACTION").map_err(err)?;
        c.query(&format!("CREATE NODE TABLE IF NOT EXISTS Node({}, PRIMARY KEY(id))", cols(NODE))).map_err(err)?;
        for k in EdgeKind::ALL {
            c.query(&format!("CREATE REL TABLE IF NOT EXISTS {}(FROM Node TO Node, {})", k.as_str(), cols(EDGE))).map_err(err)?;
        }
        c.query("COMMIT").map_err(err)?;
    }
    Ok(State { db, file: file.into() })
}

enum Col { I(Vec<i64>), S(Vec<String>) }
fn node_cols(ns: &[&NodeRow]) -> Vec<Col> {
    let i = |f: &dyn Fn(&NodeRow) -> i64| Col::I(ns.iter().map(|n| f(n)).collect());
    let s = |f: &dyn Fn(&NodeRow) -> &str| Col::S(ns.iter().map(|n| f(n).to_string()).collect());
    vec![
        i(&|n| n.id.0 as i64), i(&|n| n.kind as i64), s(&|n| &n.sub), s(&|n| &n.name), s(&|n| &n.qname), s(&|n| &n.path),
        s(&|n| &n.lang), s(&|n| &n.signature), s(&|n| &n.text), i(&|n| n.start as i64), i(&|n| n.end as i64),
        i(&|n| n.name_start as i64), i(&|n| n.name_end as i64), i(&|n| n.line as i64), i(&|n| n.end_line as i64),
        i(&|n| n.exported as i64 | (n.public as i64) << 1), i(&|n| n.ast_hash as i64), i(&|n| n.shape_hash as i64), i(&|n| n.views as i64), s(&|n| &n.attrs),
    ]
}
fn edge_cols(es: &[&EdgeRow]) -> Vec<Col> {
    let i = |f: &dyn Fn(&EdgeRow) -> i64| Col::I(es.iter().map(|n| f(n)).collect());
    let s = |f: &dyn Fn(&EdgeRow) -> &str| Col::S(es.iter().map(|n| f(n).to_string()).collect());
    vec![
        i(&|e| e.src.0 as i64), i(&|e| e.dst.0 as i64), s(&|e| &e.path), i(&|e| e.start as i64), i(&|e| e.end as i64),
        i(&|e| e.line as i64), i(&|e| e.view as i64), i(&|e| e.confidence as i64), i(&|e| e.best as i64), s(&|e| &e.detail),
    ]
}
fn batch(names: &[&str], cols: Vec<Col>) -> Result<RecordBatch> {
    let mut fields = Vec::new();
    let mut arrays: Vec<ArrayRef> = Vec::new();
    for (n, c) in names.iter().zip(cols) {
        match c {
            Col::I(v) => { fields.push(Field::new(*n, DataType::Int64, false)); arrays.push(Arc::new(Int64Array::from(v))); }
            Col::S(v) => { fields.push(Field::new(*n, DataType::Utf8, false)); arrays.push(Arc::new(StringArray::from(v))); }
        }
    }
    RecordBatch::try_new(Arc::new(Schema::new(fields)), arrays).map_err(err)
}
const NODE_RET: &str = "n.id,n.kind,n.sub,n.name,n.qname,n.path,n.lang,n.signature,n.text,n.s,n.e,n.ns,n.ne,n.line,n.eline,n.exported,n.ast,n.shape,n.views,n.attrs";
const EDGE_RET: &str = "a.id,b.id,r.path,r.s,r.e,r.line,r.view,r.conf,r.best,r.detail";

fn int(v: &Value) -> i64 {
    match v { Value::Int64(i) => *i, _ => 0 }
}
fn text(v: &mut Value) -> String {
    match std::mem::replace(v, Value::Bool(false)) { Value::String(s) => s, _ => String::new() }
}
fn to_node(mut v: Vec<Value>) -> NodeRow {
    NodeRow {
        id: NodeId(int(&v[0]) as u64), kind: NodeKind::from_code(int(&v[1]) as u8), sub: text(&mut v[2]), name: text(&mut v[3]),
        qname: text(&mut v[4]), path: text(&mut v[5]), lang: text(&mut v[6]), signature: text(&mut v[7]), text: text(&mut v[8]),
        start: int(&v[9]) as u32, end: int(&v[10]) as u32, name_start: int(&v[11]) as u32, name_end: int(&v[12]) as u32,
        line: int(&v[13]) as u32, end_line: int(&v[14]) as u32, exported: int(&v[15]) & 1 != 0, public: int(&v[15]) & 2 != 0, ast_hash: int(&v[16]) as u64,
        shape_hash: int(&v[17]) as u64, views: int(&v[18]) as u32, attrs: text(&mut v[19]),
    }
}
fn to_edge(kind: EdgeKind, mut v: Vec<Value>) -> EdgeRow {
    EdgeRow {
        src: NodeId(int(&v[0]) as u64), dst: NodeId(int(&v[1]) as u64), kind, path: text(&mut v[2]).into(), start: int(&v[3]) as u32,
        end: int(&v[4]) as u32, line: int(&v[5]) as u32, view: ViewId::from_code(int(&v[6]) as u8),
        confidence: Confidence::from_code(int(&v[7]) as u8), best: int(&v[8]) != 0, detail: text(&mut v[9]),
    }
}
fn rows(c: &Connection, q: &str, params: Vec<(&str, Value)>) -> Result<Vec<Vec<Value>>> {
    let r = if params.is_empty() { c.query(q) } else {
        let mut p = c.prepare(q).map_err(err)?;
        c.execute(&mut p, params)
    }.map_err(err)?;
    r.into_iter().map(|x| x.map_err(err)).collect()
}
fn column<T: 'static>(b: &RecordBatch, i: usize) -> Result<&T> {
    b.column(i).as_any().downcast_ref::<T>().ok_or_else(|| err(format!("column {i} came back as {}", b.column(i).data_type())))
}
fn ids(v: impl Iterator<Item = NodeId>) -> Value {
    let set: FxHashSet<i64> = v.map(|i| i.0 as i64).collect();
    Value::List(LogicalType::Int64, set.into_iter().map(Value::Int64).collect())
}

impl LadybugGraph {
    /// Stream whole edge tables, keeping what `keep` accepts.
    fn scan(&self, kinds: &[EdgeKind], keep: &dyn Fn(&EdgeRow) -> bool) -> Result<Vec<EdgeRow>> {
        let _turn = self.wide.lock().unwrap();
        self.with(|c| {
            let mut out = Vec::new();
            let mut paths: FxHashMap<String, Arc<str>> = FxHashMap::default();
            for k in kinds {
                let mut r = c.query(&format!("MATCH (a:Node)-[r:{}]->(b:Node) RETURN {EDGE_RET}", k.as_str())).map_err(err)?;
                for b in r.iter_arrow(100_000).map_err(err)? {
                    let i: Vec<&Int64Array> = [0, 1, 3, 4, 5, 6, 7, 8].iter().map(|c| column::<Int64Array>(&b, *c)).collect::<Result<_>>()?;
                    let (p, d) = (column::<StringArray>(&b, 2)?, column::<StringArray>(&b, 9)?);
                    for x in 0..b.num_rows() {
                        let path = match paths.get(p.value(x)) { Some(a) => a.clone(), None => { let a: Arc<str> = p.value(x).into(); paths.insert(p.value(x).into(), a.clone()); a } };
                        let e = EdgeRow {
                            src: NodeId(i[0].value(x) as u64), dst: NodeId(i[1].value(x) as u64), kind: *k, path, start: i[2].value(x) as u32, end: i[3].value(x) as u32, line: i[4].value(x) as u32,
                            view: ViewId::from_code(i[5].value(x) as u8), confidence: Confidence::from_code(i[6].value(x) as u8), best: i[7].value(x) != 0, detail: d.value(x).to_string(),
                        };
                        if keep(&e) { out.push(e); }
                    }
                }
            }
            Ok(out)
        })
    }
}

impl GraphStore for LadybugGraph {
    fn capabilities(&self) -> GraphCapabilities {
        GraphCapabilities { name: "ladybug", persistent: true, remote: false, raw_dialect: Some("cypher"), at_hand: false }
    }
    fn fill(&self, files: &mut dyn Iterator<Item = Batch>) -> Result<()> {
        let mut state = self.state.write().unwrap();
        let n: u64 = state.file.trim_start_matches("graph-").trim_end_matches(".lbdb").parse().unwrap_or(0);
        let file = format!("graph-{}.lbdb", n + 1);
        let _ = std::fs::remove_file(self.dir.join(&file));
        let next = open_file(&self.dir, &file, self.buffer)?;
        {
            let c = Connection::new(&next.db).map_err(err)?;
            // Not one transaction: it keeps all its pages in memory. Nothing is
            // lost without, as the file counts only once CURRENT names it.
            bulk::load(&c, &self.dir.join("bulk"), files)?;
            c.query("CHECKPOINT").map_err(err)?;
        }
        let tmp = self.dir.join("CURRENT.tmp");
        std::fs::write(&tmp, &file)?;
        std::fs::rename(tmp, self.dir.join("CURRENT"))?;
        *state = next;
        self.sweep(&file);
        Ok(())
    }
    fn apply(&self, d: &GraphDelta) -> Result<()> {
        let _guard = self.state.write().unwrap();
        let c = Connection::new(&_guard.db).map_err(err)?;
        c.query("BEGIN TRANSACTION").map_err(err)?;
        let done = apply_in(&c, d);
        match done {
            Ok(()) => c.query("COMMIT").map(|_| ()).map_err(err),
            Err(e) => { let _ = c.query("ROLLBACK"); Err(e) }
        }
    }
    fn nodes(&self, q: &NodeQuery) -> Result<Vec<NodeRow>> {
        let mut w = Vec::new();
        let mut p = Vec::new();
        if let Some(i) = &q.ids {
            if i.is_empty() { return Ok(vec![]); }
            p.push(("ids", ids(i.iter().copied())));
        }
        if let Some(k) = q.kind { w.push(format!("n.kind = {}", k as i64)); }
        if let Some(n) = &q.name { w.push("n.name = $name".into()); p.push(("name", Value::String(n.clone()))); }
        if let Some(n) = &q.contains { w.push("lower(n.qname) CONTAINS $part".into()); p.push(("part", Value::String(n.clone()))); }
        if let Some(v) = &q.paths {
            if v.is_empty() { return Ok(vec![]); }
            w.push("list_contains($paths, n.path)".into());
            p.push(("paths", Value::List(LogicalType::String, v.iter().map(|s| Value::String(s.clone())).collect())));
        }
        let head = if q.ids.is_some() { "UNWIND $ids AS i MATCH (n:Node {id: i})" } else { "MATCH (n:Node)" };
        let w = if w.is_empty() { String::new() } else { format!(" WHERE {}", w.join(" AND ")) };
        let l = q.limit.map_or(String::new(), |l| format!(" LIMIT {l}"));
        let q_is_scan = q.ids.is_none();
        let _turn = (q_is_scan && q.limit.is_none()).then(|| self.wide.lock().unwrap());
        let q = format!("{head}{w} RETURN {NODE_RET}{l}");
        if !p.is_empty() && q_is_scan {
            // Reading every column during a scan is slow; find the ids first.
            let found: Vec<i64> = self.with(|c| Ok(rows(c, &format!("{head}{w} RETURN n.id{l}"), p.clone())?.iter().map(|r| int(&r[0])).collect()))?;
            if found.is_empty() { return Ok(vec![]); }
            if found.len() <= 4_000 {
                return self.nodes(&NodeQuery { ids: Some(found.into_iter().map(|i| NodeId(i as u64)).collect()), ..Default::default() });
            }
        }
        if !p.is_empty() { return self.with(|c| Ok(rows(c, &q, p)?.into_iter().map(to_node).collect())); }
        self.with(|c| {
            let mut out = Vec::new();
            let mut r = c.query(&q).map_err(err)?;
            for b in r.iter_arrow(50_000).map_err(err)? {
                let i = |c| column::<Int64Array>(&b, c);
                let s = |c| column::<StringArray>(&b, c);
                let (id, kind, sub, name, qname, path, lang, sig, text) = (i(0)?, i(1)?, s(2)?, s(3)?, s(4)?, s(5)?, s(6)?, s(7)?, s(8)?);
                let (st, en, ns, ne, li, el, ex, ast, sh, vi, at) = (i(9)?, i(10)?, i(11)?, i(12)?, i(13)?, i(14)?, i(15)?, i(16)?, i(17)?, i(18)?, s(19)?);
                for x in 0..b.num_rows() {
                    let (u, t) = (|a: &Int64Array| a.value(x) as u32, |a: &StringArray| a.value(x).to_string());
                    out.push(NodeRow {
                        id: NodeId(id.value(x) as u64), kind: NodeKind::from_code(kind.value(x) as u8), sub: t(sub), name: t(name), qname: t(qname), path: t(path), lang: t(lang), signature: t(sig), text: t(text),
                        start: u(st), end: u(en), name_start: u(ns), name_end: u(ne), line: u(li), end_line: u(el), exported: ex.value(x) & 1 != 0, public: ex.value(x) & 2 != 0, ast_hash: ast.value(x) as u64, shape_hash: sh.value(x) as u64, views: u(vi), attrs: t(at),
                    });
                }
            }
            Ok(out)
        })
    }
    fn edges(&self, q: &EdgeQuery) -> Result<Vec<EdgeRow>> {
        if q.of.is_empty() { return Ok(vec![]); }
        let kinds: &[EdgeKind] = if q.kinds.is_empty() { &EdgeKind::ALL } else { &q.kinds };
        let of: FxHashSet<NodeId> = q.of.iter().copied().collect();
        // Many keys in one query become a join that needs a very large buffer.
        // A few keys are looked up one by one; for more, one scan is cheaper.
        if of.len() > 256 {
            return self.scan(kinds, &|e: &EdgeRow| (!q.best_only || e.best) && of.contains(match q.direction { Direction::Out => &e.src, Direction::In => &e.dst }));
        }
        let best = if q.best_only { " WHERE r.best = 1" } else { "" };
        let v: Vec<Vec<EdgeRow>> = kinds.par_iter().map(|k| self.with(|c| {
            let k_ = k.as_str();
            let mut p = c.prepare(&match q.direction {
                Direction::Out => format!("MATCH (a:Node {{id: $id}})-[r:{k_}]->(b:Node){best} RETURN {EDGE_RET}"),
                Direction::In => format!("MATCH (a:Node)-[r:{k_}]->(b:Node {{id: $id}}){best} RETURN {EDGE_RET}"),
            }).map_err(err)?;
            let mut out = Vec::new();
            for i in &of {
                for r in c.execute(&mut p, vec![("id", Value::Int64(i.0 as i64))]).map_err(err)? { out.push(to_edge(*k, r.map_err(err)?)); }
            }
            Ok(out)
        })).collect::<Result<_>>()?;
        Ok(v.concat())
    }
    fn edges_of_file(&self, path: &str) -> Result<Vec<EdgeRow>> {
        let v: Vec<Vec<EdgeRow>> = EdgeKind::ALL.par_iter().map(|k| self.with(|c| {
            let q = format!("MATCH (a:Node)-[r:{}]->(b:Node) WHERE r.path = $p RETURN {EDGE_RET}", k.as_str());
            Ok(rows(c, &q, vec![("p", Value::String(path.into()))])?.into_iter().map(|v| to_edge(*k, v)).collect())
        })).collect::<Result<_>>()?;
        Ok(v.concat())
    }
    fn all_edges(&self) -> Result<Vec<EdgeRow>> { self.scan(&EdgeKind::ALL, &|_| true) }
    fn clear(&self) -> Result<()> {
        self.fill(&mut std::iter::empty())
    }
    fn raw(&self, query: &str) -> Result<(Vec<String>, Vec<Vec<serde_json::Value>>)> {
        // `raw` is read-only. Ladybug itself decides what a write is.
        self.with(|c| {
            let p = c.prepare(query).map_err(err)?;
            if !p.is_read_only() {
                return Err(Error::invalid("raw queries must be read-only"));
            }
            let r = c.query(query).map_err(err)?;
            let names = r.get_column_names();
            let rows = r.into_iter().map(|row| Ok(row.map_err(err)?.into_iter().map(|v| match v {
                Value::Int64(i) => i.into(), Value::String(s) => s.into(), Value::Double(d) => d.into(),
                Value::Bool(b) => b.into(), Value::Null(_) => serde_json::Value::Null, v => v.to_string().into(),
            }).collect())).collect::<Result<_>>()?;
            Ok((names, rows))
        })
    }
}

fn apply_in(c: &Connection, d: &GraphDelta) -> Result<()> {
    if !d.replace_edges_of.is_empty() {
        let ps = Value::List(LogicalType::String, d.replace_edges_of.iter().map(|p| Value::String(p.clone())).collect());
        // By owner alone: `impl Trait for Type` starts at the type, which may
        // be in another file.
        for k in EdgeKind::ALL {
            let q = format!("MATCH (a:Node)-[r:{}]->(b:Node) WHERE list_contains($ps, r.path) DELETE r", k.as_str());
            rows(c, &q, vec![("ps", ps.clone())])?;
        }
    }
    if !d.remove_nodes.is_empty() {
        rows(c, "UNWIND $ids AS i MATCH (n:Node {id: i}) DETACH DELETE n", vec![("ids", ids(d.remove_nodes.iter().copied()))])?;
    }
    let mut p = c.prepare(&{
        let set = NODE[1..].iter().map(|(n, _)| format!("n.{n} = ${n}")).collect::<Vec<_>>().join(", ");
        format!("MERGE (n:Node {{id: $id}}) SET {set}")
    }).map_err(err)?;
    let refs: Vec<&NodeRow> = d.upsert_nodes.iter().collect();
    let cols = node_cols(&refs);
    for i in 0..refs.len() {
        let params = NODE.iter().zip(&cols).map(|((n, _), c)| (*n, cell(c, i))).collect();
        c.execute(&mut p, params).map_err(err)?;
    }
    let mut seen = FxHashSet::default();
    let mut by: FxHashMap<EdgeKind, Vec<&EdgeRow>> = FxHashMap::default();
    d.add_edges.iter().filter(|e| seen.insert(*e)).for_each(|e| by.entry(e.kind).or_default().push(e));
    for (k, es) in by {
        let props = EDGE.iter().map(|(n, _)| format!("{n}: ${n}")).collect::<Vec<_>>().join(", ");
        let mut p = c.prepare(&format!("MATCH (a:Node {{id: $src}}), (b:Node {{id: $dst}}) CREATE (a)-[:{} {{{props}}}]->(b)", k.as_str())).map_err(err)?;
        let cols = edge_cols(&es);
        for i in 0..es.len() {
            let names = ["src", "dst"].into_iter().chain(EDGE.iter().map(|x| x.0));
            c.execute(&mut p, names.zip(&cols).map(|(n, c)| (n, cell(c, i))).collect()).map_err(err)?;
        }
    }
    Ok(())
}
fn cell(c: &Col, i: usize) -> Value {
    match c { Col::I(v) => Value::Int64(v[i]), Col::S(v) => Value::String(v[i].clone()) }
}
