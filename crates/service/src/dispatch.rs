use crate::{Reply, Request};
use aperture_lib::{Aperture, fronts};
use aperture_lib::engine::*;
use aperture_lib::annotations::{AnnotationFilter, new_annotation_id};
use aperture_lib::model::*;
use aperture_lib::store_api::{Direction, NodeQuery};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use std::sync::{Mutex, RwLock, RwLockWriteGuard, TryLockError};
use std::time::{Duration, Instant};

pub struct Service {
    pub aperture: Aperture,
    /// Queries read a settled index; updates wait for them and exclude them.
    pub(crate) gate: RwLock<()>,
    last: Mutex<Option<Instant>>,
    stats: Mutex<IndexStats>,
    pub(crate) precise: crate::precise::Precise,
}
struct Args<'a> { op: &'a str, map: &'a Map<String, Value>, seen: Mutex<Vec<&'static str>>, /// What to say along with the answer.
    told: Mutex<Vec<String>> }
impl Args<'_> {
    fn opt<T: DeserializeOwned>(&self, k: &'static str) -> Result<Option<T>> {
        self.seen.lock().unwrap().push(k);
        match self.map.get(k) { None | Some(Value::Null) => Ok(None), Some(v) => serde_json::from_value(v.clone()).map(Some).map_err(|e| Error::invalid(format!("`{k}`: {e}"))) }
    }
    fn get<T: DeserializeOwned + Default>(&self, k: &'static str) -> Result<T> { Ok(self.opt(k)?.unwrap_or_default()) }
    fn need(&self, k: &'static str) -> Result<String> { self.opt::<String>(k)?.filter(|s| !s.is_empty()).ok_or_else(|| Error::invalid(format!("{} needs `{k}`", self.op))) }
    fn direction(&self, usual: Direction) -> Result<Direction> {
        match self.opt::<String>("direction")?.as_deref() { None => Ok(usual), Some("in") => Ok(Direction::In), Some("out") => Ok(Direction::Out), Some(x) => Err(Error::invalid(format!("direction `{x}`; use in or out"))) }
    }
    /// A misspelled option must not be ignored silently.
    fn done(&self) -> Result<()> {
        let s = self.seen.lock().unwrap();
        match self.map.keys().find(|k| !s.contains(&k.as_str())) { Some(k) => Err(Error::invalid(format!("{} has no argument `{k}`; it accepts: {}", self.op, s.join(", ")))), None => Ok(()) }
    }
}
/// What can happen to a definition between two revisions.
const CHANGES: [&str; 6] = ["added", "removed", "moved", "renamed", "signature", "modified"];
fn js(v: impl Serialize) -> Result<Value> { serde_json::to_value(v).map_err(|e| Error::backend("json", e)) }
enum Out { One(Value), /// The full list, or its start, and how many there are.
    List(Vec<Value>, usize), /// An object with one list field that pages.
    Within(Value, &'static str, usize) }
fn list<T: Serialize>(v: impl IntoIterator<Item = T>, total: usize) -> Result<Out> { Ok(Out::List(v.into_iter().map(js).collect::<Result<_>>()?, total)) }
fn full<T: Serialize>(v: Vec<T>) -> Result<Out> { let n = v.len(); list(v, n) }

/// Waits until it is this one's turn, or nobody waits for it any more.
pub(crate) fn turn<T>(watch: &Progress, mut take: impl FnMut() -> Option<T>) -> Result<T> {
    if let Some(t) = take() { return Ok(t); }
    let _step = watch.step("wait for other questions to end", 0);
    loop {
        if let Some(t) = take() { return Ok(t); }
        watch.check()?;
        std::thread::sleep(Duration::from_millis(2));
    }
}

const NO_INDEX: &str = "this project has no index yet. Make it once with `aperture index`: it takes seconds for the code of most projects, and up to minutes for a long history. Later commands keep it up to date by themselves. To have it made whenever it is missing, add --auto-index, or `auto_index = true` to aperture.toml";
impl Service {
    pub fn new(aperture: Aperture) -> Self { Service { aperture, gate: RwLock::new(()), last: Mutex::new(None), stats: Default::default(), precise: Default::default() } }

    /// Load the graph once the index has been quiet for a moment, so that the
    /// next question is answered from memory. Ends with the service.
    pub fn keep_warm(self: &std::sync::Arc<Self>) {
        let weak = std::sync::Arc::downgrade(self);
        let idle = Duration::from_secs(self.aperture.config().limits.of(&fronts::IDLE));
        std::thread::spawn(move || {
            // Wait for a pause in the edits as long as loading takes.
            let (mut seen, mut quiet, mut pause) = (0, Instant::now(), Duration::from_millis(60));
            let mut rested = None;
            loop {
                std::thread::sleep(Duration::from_millis(30));
                let Some(s) = weak.upgrade() else { return };
                let last = *s.last.lock().unwrap();
                if last != rested && last.is_some_and(|t| t.elapsed() >= idle) { s.aperture.rest(); rested = last; }
                let now = s.aperture.generation();
                if now != seen { (seen, quiet) = (now, Instant::now()); }
                // Writing blocks the next edit for a moment, so wait for a pause.
                if quiet.elapsed() >= Duration::from_secs(2) { let _ = s.aperture.settle(); }
                if now != 0 && quiet.elapsed() >= pause && s.aperture.loaded().is_none() {
                    let t = Instant::now();
                    let _ = s.aperture.warm();
                    pause = t.elapsed().clamp(Duration::from_millis(60), Duration::from_secs(1));
                }
            }
        });
    }
    /// To write while nobody reads. Who waits for it asks again and again: to
    /// stand in the queue of the lock would hold up those who only read.
    pub(crate) fn alone(&self) -> Option<RwLockWriteGuard<'_, ()>> { match self.gate.try_write() { Ok(g) => Some(g), Err(TryLockError::WouldBlock) => None, Err(TryLockError::Poisoned(g)) => Some(g.into_inner()) } }
    /// Requests that arrive together share one refresh.
    pub(crate) fn refresh(&self, watch: &Progress) -> Result<()> {
        let asked = Instant::now();
        let mut last = turn(watch, || match self.last.try_lock() { Ok(g) => Some(g), Err(TryLockError::WouldBlock) => None, Err(TryLockError::Poisoned(g)) => Some(g.into_inner()) })?;
        if last.is_some_and(|t| t >= asked) { return Ok(()); }
        let mut t = Instant::now();
        let mut stats = None;
        // While someone reads, the index can only be looked at. That is enough
        // if nothing changed, so a long question holds up nobody.
        let gate = match self.alone() { None => { stats = self.aperture.refreshed(watch)?; None } g => g };
        if stats.is_none() {
            let _w = match gate { Some(g) => g, None => turn(watch, || self.alone())? };
            t = Instant::now();
            stats = Some(self.aperture.refresh_with(watch)?);
        }
        *self.stats.lock().unwrap() = stats.expect("one of both");
        *last = Some(t);
        Ok(())
    }
    pub fn call(&self, r: &Request) -> Result<Reply> { self.call_with(r, &Progress::default()) }
    /// `watch` says how far it is, and stops what takes long.
    pub fn call_with(&self, r: &Request, watch: &Progress) -> Result<Reply> {
        let a = Args { op: &r.op, map: &r.args, seen: Mutex::default(), told: Mutex::default() };
        let limit = a.opt::<usize>("limit")?.unwrap_or(100).clamp(1, 1_000_000);
        let max_bytes = a.opt::<usize>("max_bytes")?.unwrap_or(usize::MAX).max(2000);
        let from: usize = match a.opt::<String>("cursor")? { None => 0, Some(c) => c.parse().map_err(|_| Error::invalid("bad cursor"))? };
        let write = matches!(r.op.as_str(), "rebuild" | "import_view" | "backfill" | "annotate" | "annotation_remove" | "annotation_confirm");
        // Limits and rendering have nothing to do with the code.
        // Neither does the list of what can be asked.
        let lists = matches!(r.op.as_str(), "catalogue" | "analyses" | "extensions");
        let new = self.aperture.asks_first() && !self.aperture.indexed();
        if new && !lists && !matches!(r.op.as_str(), "refresh" | "rebuild" | "limits" | "render") { return Err(Error::invalid(NO_INDEX)); }
        if !matches!(r.op.as_str(), "rebuild" | "limits" | "render") && !lists { self.refresh(watch)?; }
        let out = if r.op == "precise" {
            // Takes the gate itself, and only to store the result.
            a.done()?;
            full(self.index_precisely()?)?
        } else if write { let _g = turn(watch, || self.alone())?; self.run(&a, from + limit, watch)? } else { let _g = self.gate.read().unwrap(); self.run(&a, from + limit, watch)? };
        let mut reply = Reply { schema: 1, snapshot: self.aperture.generation(), truncated: false, total: None, next_cursor: None, warnings: self.aperture.warnings.clone(), data: Value::Null };
        reply.warnings.append(&mut a.told.lock().unwrap());
        let mut page = |v: Vec<Value>, total: usize, room: usize| {
            let (mut size, mut out) = (0, vec![]);
            for x in v.into_iter().skip(from).take(limit) {
                size += x.to_string().len() + 1;
                // One oversized item is still better than none.
                if size > room && !out.is_empty() { break; }
                out.push(x);
            }
            let end = from + out.len();
            reply.total = Some(total);
            reply.truncated = end < total;
            if end < total { reply.next_cursor = Some(end.to_string()); }
            Value::Array(out)
        };
        reply.data = match out {
            Out::One(v) => {
                let s = v.to_string();
                if s.len() > max_bytes { return Err(Error::invalid(format!("the answer is {} bytes, over the limit of {max_bytes}; narrow the request with a path or a lower limit", s.len()))); }
                v
            }
            Out::List(v, n) => {
                let says = (r.op == "diff" && n > limit).then(|| CHANGES.iter().filter_map(|c| { let k = v.iter().filter(|x| x["change"] == **c).count(); (k > 0).then(|| format!("{k} {c}")) }).collect::<Vec<_>>().join(", "));
                let data = page(v, n, max_bytes);
                if let Some(s) = says { reply.warnings.push(format!("in all {s}; `only`, `kind` and `path` pick some of them")); }
                data
            }
            Out::Within(mut o, k, n) => { let Value::Array(v) = o[k].take() else { return Err(Error::backend("service", "paged field is not a list")) }; let p = page(v, n, max_bytes.saturating_sub(o.to_string().len())); o[k] = p; o }
        };
        Ok(reply)
    }

    fn run(&self, a: &Args, take: usize, watch: &Progress) -> Result<Out> {
        let e = &self.aperture;
        match a.op {
            "status" => self.status(a),
            "refresh" => { a.done()?; Ok(Out::One(js(&*self.stats.lock().unwrap())?)) }
            "read_history" => self.read_history(a, watch),
            "rebuild" => { a.done()?; Ok(Out::One(js(e.rebuild()?)?)) }
            "outline" => { let p: String = a.get("path")?; a.done()?; full(e.outline(&p)?) }
            "symbols" => {
                let f = SymbolFilter { name: a.opt("name")?, kind: a.opt("kind")?, path: a.opt("path")?, exported: a.opt("exported")?, limit: take };
                a.done()?;
                let (v, n) = e.symbols(&f)?;
                list(v, n)
            }
            "symbol" => self.symbol(a),
            "read" => { let t = a.need("target")?; let n = a.opt("lines")?.unwrap_or(2000); a.done()?; Ok(Out::One(js(e.read(&t, n)?)?)) }
            "grep" => {
                let p = a.need("pattern")?;
                let o = GrepOptions { ignore_case: a.get("ignore_case")?, literal: a.get("literal")?, glob: a.get("glob")?, context: a.get::<usize>("context")?.min(20), limit: take };
                a.done()?;
                let (v, n) = e.grep(&p, &o)?;
                list(v, n)
            }
            "search" => {
                let (q, k): (String, Vec<NodeKind>) = (a.need("query")?, a.get("kinds")?);
                a.done()?;
                let v = e.search(&q, &k, take + 1)?;
                full(v)
            }
            "goto" => { let t = a.need("at")?; a.done()?; let p = parse_place(&t); let l = p.start.ok_or_else(|| Error::invalid("`at` must look like path:line or path:line:column"))?; full(e.goto(&p.path, l, p.column)?.iter().map(SymbolRef::from).collect()) }
            "refs" => {
                let (t, p, k): (_, Policy, Vec<EdgeKind>) = (a.need("target")?, a.get("policy")?, a.get("kinds")?);
                a.done()?;
                let r = e.refs(&t, p, &k, take)?;
                let n = r.total;
                Ok(Out::Within(js(r)?, "references", n))
            }
            "calls" => self.calls(a, take),
            "deps" => self.deps(a, watch),
            "comments" => { let (t, m): (String, Option<String>) = (a.get("target")?, a.opt("marker")?); a.done()?; let (v, n) = e.comments(&t, m.as_deref(), take)?; list(v, n) }
            "annotate" => {
                let (t, k, b, d, w) = (a.get::<String>("target")?, a.need("kind")?, a.need("body")?, a.opt("data")?, a.opt("author")?.unwrap_or_else(|| "unknown".to_string()));
                let id = a.opt("id")?.unwrap_or_else(new_annotation_id);
                a.done()?;
                Ok(Out::One(js(e.annotations().add_as(&id, &t, &k, &b, d, &w)?)?))
            }
            "annotations" => { let f = AnnotationFilter { target: a.opt("target")?, kind: a.opt("kind")?, status: a.opt("status")?, author: a.opt("author")? }; a.done()?; full(e.annotations().list(&f)?) }
            "annotation_remove" => { let i = a.need("id")?; a.done()?; e.annotations().remove(&i)?; Ok(Out::One(json!({ "removed": i }))) }
            "annotation_confirm" => { let (i, b): (_, Option<String>) = (a.need("id")?, a.opt("body")?); a.done()?; Ok(Out::One(js(e.annotations().confirm(&i, b.as_deref())?)?)) }
            "annotation_plan" => { let k = a.need("kind")?; a.done()?; let (v, n) = e.annotations().plan(&k, take)?; list(v, n) }
            "history" => { let t = a.need("target")?; a.done()?; let v = e.history().symbol(&t, take + 1)?; full(v) }
            "log" => {
                let t: String = a.get("path")?;
                a.done()?;
                let v = e.stores().vcs.as_ref().ok_or_else(|| Error::invalid("not a Git repository"))?;
                full(if t.is_empty() { v.history("HEAD", take + 1)? } else { v.file_history(&t, take + 1)? })
            }
            "blame" => { let t = a.need("target")?; a.done()?; Ok(Out::One(js(e.history().blame(&t)?)?)) }
            "diff" => self.diff(a),
            "backfill" => { let n = a.opt("commits")?.unwrap_or(1000); a.done()?; Ok(Out::One(js(e.history().backfill(n)?)?)) }
            "import_view" => self.import_view(a),
            "limits" => {
                a.done()?;
                let l = &e.config().limits;
                full(e.modules().limits.iter().map(|x| json!({ "name": x.name, "value": l.of(x), "default": x.default, "least": x.least, "most": x.most, "about": x.about })).collect::<Vec<_>>())
            }
            "analyses" => { a.done()?; full(e.analyses()) }
            "catalogue" => self.catalogue(a),
            "analyze" => {
                let (n, about, p) = (a.need("analysis")?, a.opt::<String>("subject")?.filter(|s| !s.is_empty()), a.get::<Map<String, Value>>("params")?);
                a.done()?;
                Ok(Out::One(js(e.analyze_with(&n, about.as_deref(), &p, watch)?)?))
            }
            "render" => {
                let (r, f): (Value, _) = (a.get("report")?, a.need("format")?);
                a.done()?;
                let r: Report = serde_json::from_value(r).map_err(|x| Error::invalid(format!("report: {x}")))?;
                Ok(Out::One(e.render(&r, &f)?.into()))
            }
            "query" => {
                let q = a.need("query")?;
                a.done()?;
                let (cols, rows) = e.raw(&q)?;
                full(rows.into_iter().map(|r| cols.iter().cloned().zip(r).collect::<Map<_, _>>()).collect())
            }
            "extensions" => { a.done()?; full(e.modules().extensions.iter().flat_map(|x| x.commands().into_iter().map(|m| json!({ "language": x.language(), "command": m }))).collect()) }
            "extension" => {
                let (l, c, about, p) = (a.need("language")?, a.need("command")?, a.opt::<String>("subject")?.filter(|s| !s.is_empty()), a.get::<Map<String, Value>>("params")?);
                a.done()?;
                Ok(Out::One(e.ask_language(&l, &c, about.as_deref(), &p, watch)?))
            }
            o => Err(Error::invalid(format!("unknown operation `{o}`"))),
        }
    }
    fn status(&self, a: &Args) -> Result<Out> {
        let e = &self.aperture;
        a.done()?;
        let lang: Vec<_> = e.modules().languages.iter().map(|l| l.id()).collect();
        Ok(Out::One(json!({ "root": e.root(), "index": e.index_dir()?, "snapshot": e.generation(), "views": e.coverage(), "indexers": self.precise_status(), "languages": lang, "formats": e.modules().renderers.iter().map(|r| r.id()).collect::<Vec<_>>(), "history": e.stores().vcs.as_ref().and_then(|v| v.head().ok().flatten()) })))
    }
    /// The same door that questions use, so that it reads what they need.
    fn read_history(&self, a: &Args, watch: &Progress) -> Result<Out> {
        let e = &self.aperture;
        a.done()?;
        let asks = e.asks_first();
        e.ask_first(false);
        let r = if e.has_history() { e.analyze_with("ask", None, json!({ "query": "find functions f sort by f.changes limit 1" }).as_object().unwrap(), watch).map(|_| true) } else { Ok(false) };
        e.ask_first(asks);
        Ok(Out::One(json!({ "read": r? })))
    }
    fn symbol(&self, a: &Args) -> Result<Out> {
        let e = &self.aperture;
        let t = a.need("target")?;
        a.done()?;
        let n = e.select(&t)?;
        let g = e.graph_near(n.id, &[Direction::In, Direction::Out], &EdgeKind::USES, 1)?;
        let i = g.idx(n.id).ok_or_else(|| Error::not_found("symbol in graph"))?;
        let count = |k: &dyn Fn(EdgeKind) -> bool, inn: bool| if inn { g.inc(i).filter(|e| k(e.0.kind)).count() } else { g.out(i).filter(|e| k(e.0.kind)).count() };
        let attrs: Value = serde_json::from_str(&n.attrs).unwrap_or(Value::Null);
        let notes = e.annotations().list(&AnnotationFilter { target: Some(n.id.to_string()), ..Default::default() })?;
        let views: Vec<_> = ViewId::ALL.into_iter().filter(|v| n.seen_by(*v)).map(|v| v.as_str()).collect();
        Ok(Out::One(json!({ "symbol": SymbolRef::from(&n), "views": views, "attributes": attrs, "used": count(&|k| k.is_use(), true), "callers": count(&|k| k == EdgeKind::Calls, true), "callees": count(&|k| k == EdgeKind::Calls, false), "annotations": notes })))
    }
    fn calls(&self, a: &Args, take: usize) -> Result<Out> {
        let e = &self.aperture;
        let (t, d, n) = (a.need("target")?, a.direction(Direction::In)?, a.opt("depth")?.unwrap_or(1));
        a.done()?;
        let (tree, cut, open) = e.calls(&t, d, n, take)?;
        let mut r = Report::new(if d == Direction::In { "Callers" } else { "Callees" }, Shape::Tree { root: tree });
        if let Shape::Tree { root } = &r.shape && !root.children.is_empty() && !cut { r.notes.push(format!("{}: {}.", if d == Direction::In { "Direct callers" } else { "Called directly" }, root.children.len())); }
        if cut { r = r.note("Cut at the limit; raise `limit` for more."); }
        if d == Direction::In && let Shape::Tree { root } = &r.shape && let Some(id) = root.at.as_ref().and_then(|l| l.id) && let Some(n) = e.nodes(&NodeQuery { ids: Some(vec![id]), ..Default::default() })?.pop()
            && SymbolKind::parse(&n.sub).is_some_and(|k| k.is_member()) && !e.nodes(&NodeQuery { kind: Some(NodeKind::File), paths: Some(vec![n.path.clone()]), ..Default::default() })?.iter().any(|f| f.seen_by(ViewId::Scip)) {
            r = r.note(format!("Only calls whose receiver is known are here. With those that may mean it: ask 'find functions f where f calls \"{}#{}\"'", n.path, n.qname));
        }
        // Who sees no more takes this for all.
        if open > 0 { r = r.note(format!("{open} of these {}, not shown: `depth` (`-d`), now {n}, is how many steps away they may be.{}", match (d == Direction::In, open) { (true, 1) => "has callers itself", (true, _) => "have callers themselves", (_, 1) => "calls others", _ => "call others" }, if d == Direction::In { format!(" All of them as a list, however many steps away: ask 'find functions f where f calls+ \"{t}\"'") } else { format!(" All of them as a list, however many steps away: ask 'find functions f where \"{t}\" calls+ f'") })); }
        Ok(Out::One(js(r)?))
    }
    fn deps(&self, a: &Args, watch: &Progress) -> Result<Out> {
        let e = &self.aperture;
        let (t, on, d, n, m) = (a.need("target")?, a.opt::<String>("on")?, a.direction(Direction::Out)?, a.opt("depth")?.unwrap_or(1), a.opt::<String>("mechanism")?);
        let tests: bool = a.opt("tests")?.unwrap_or(false);
        a.done()?;
        if on.is_some() || e.is_directory(&t) {
            if m.is_some() || n != 1 { return Err(Error::invalid("`depth` and `mechanism` are for the imports of one file")); }
            let mut p = Map::from_iter([("path".to_string(), Value::from(t)), ("reverse".into(), (d == Direction::In).into()), ("tests".into(), tests.into())]);
            if let Some(on) = on { p.insert("on".into(), on.into()); }
            return Ok(Out::One(js(e.analyze_with("connection", None, &p, watch)?)?));
        }
        full(e.dependencies(&t, d, n, m.as_deref())?)
    }
    fn diff(&self, a: &Args) -> Result<Out> {
        let e = &self.aperture;
        let (f, t) = (a.need("from")?, a.opt::<String>("to")?.filter(|t| t != "WORKTREE"));
        let (only, kind, path) = (a.get::<String>("only")?, a.opt::<String>("kind")?, a.get::<String>("path")?);
        a.done()?;
        let only: Vec<&str> = only.split(',').map(str::trim).filter(|w| !w.is_empty()).collect();
        if let Some(w) = only.iter().find(|w| !CHANGES.contains(w)) { return Err(Error::invalid(format!("`only` is one or more of {}, with a comma between them, and not `{w}`", CHANGES.join(", ")))); }
        if let Some(k) = kind.as_ref().filter(|k| *k != "file" && SymbolKind::parse(k).is_none()) { return Err(Error::invalid(format!("`kind` is `file` or one kind of symbol, such as function, method or struct, and not `{k}`"))); }
        let within = aperture_lib::module_api::within(&path)?;
        // As Git has it: what moved out of a directory is gone from
        // there, and what moved in is new there.
        let asked = |c: &aperture_lib::module_api::SymbolChange| only.is_empty() || only.contains(&c.change.as_str()) || c.old_path.as_deref().is_some_and(|o| match (within(o), within(&c.path)) { (true, false) => only.contains(&"removed"), (false, true) => only.contains(&"added"), _ => false });
        let (v, other): (Vec<_>, Vec<_>) = e.history().diff(&f, t.as_deref(), kind.as_ref().is_some_and(|k| k != "file"))?.into_iter()
            .filter(|c| (within(&c.path) || c.old_path.as_deref().is_some_and(&within)) && kind.as_ref().is_none_or(|k| c.kind == *k))
            .partition(asked);
        if only.iter().any(|w| matches!(*w, "added" | "removed")) {
            let left: Vec<String> = ["moved", "renamed"].into_iter().flat_map(|w| [false, true].map(|file| (w, file))).filter_map(|(w, file)| { let k = other.iter().filter(|c| c.change == w && (c.kind == "file") == file).count(); (k > 0).then(|| format!("{k} {w}{}", match (file, k) { (true, 1) => " file", (true, _) => " files", _ => "" })) }).collect();
            if !left.is_empty() { a.told.lock().unwrap().push(format!("besides these there are {}: add `moved,renamed` to `only` to see them", left.join(", "))); }
        }
        // Once is enough for what is as it was.
        let same = |mut v: Value| { if let Some(o) = v.as_object_mut() { if o.get("before") == o.get("after") { o.remove("before"); } if o.get("was_exported") == o.get("exported") { o.remove("was_exported"); } } v };
        full(v.into_iter().map(|c| js(c).map(same)).collect::<Result<Vec<_>>>()?)
    }
    fn import_view(&self, a: &Args) -> Result<Out> {
        let e = &self.aperture;
        let (v, f): (ViewId, _) = (a.opt("view")?.unwrap_or(ViewId::Scip), a.need("file")?);
        let prefix: String = a.get("prefix")?;
        a.done()?;
        let (n, rejected, st) = e.import_view(v, &std::fs::read(&f).map_err(|x| Error::invalid(format!("{f}: {x}")))?, None, &prefix)?;
        Ok(Out::One(json!({ "documents": n, "rejected": rejected.len(), "rejections": rejected.iter().take(20).collect::<Vec<_>>(), "index": st })))
    }
    /// What there is to ask, for reading: all of it, one, or what answers to
    /// some words.
    fn catalogue(&self, a: &Args) -> Result<Out> {
        use aperture_lib::module_api::catalogue::*;
        let name: String = a.get("name")?;
        a.done()?;
        let all = self.aperture.analyses();
        if name.is_empty() { return Ok(Out::One(list(&all).into())); }
        if let Some(m) = all.iter().find(|m| m.id == name) { return Ok(Out::One(page(m).into())); }
        // Several words are a search. One is a name, and a script must learn that it is wrong.
        match commands(&all, &name) { Some(t) if name.contains(' ') => Ok(Out::One((t + "\n").into())), _ => Err(Error::not_found(unknown(&all, &name))) }
    }
}

/// Any answer as a report, so every renderer works with every command.
pub fn to_report(title: &str, d: &Value) -> Report {
    if let Ok(r) = serde_json::from_value::<Report>(d.clone()) { return r; }
    let rows: Vec<&Value> = match d { Value::Array(v) => v.iter().collect(), Value::Object(o) => match o.values().find_map(|v| v.as_array().filter(|a| a.first().is_some_and(|x| x.is_object()))) { Some(v) => v.iter().collect(), None => vec![d] }, _ => vec![d] };
    fn flat(v: &Value, pre: &str, out: &mut Vec<(String, Value)>) {
        if let Value::Object(o) = v {
            for (k, x) in o {
                // A commit is asked about by its name; other ids are for programs.
                if let Some(c) = x.as_str().filter(|c| k == "id" && o.contains_key("summary") && c.len() >= 40) { out.push((format!("{pre}commit"), c[..10].into())); }
                if let Some(t) = x.as_i64().filter(|_| matches!(k.as_str(), "time" | "last_change")) { out.push((format!("{pre}{k}"), aperture_lib::date(t).into())); continue; }
                if matches!(k.as_str(), "id" | "children" | "ast_hash" | "target_hash") { continue; }
                if x.is_object() { flat(x, &format!("{pre}{k}."), out); } else if let Value::Array(a) = x { if a.iter().all(|x| !x.is_object() && !x.is_array()) { out.push((format!("{pre}{k}"), a.iter().map(|x| x.as_str().map_or_else(|| x.to_string(), String::from)).collect::<Vec<_>>().join(", ").into())); } } else { out.push((format!("{pre}{k}"), x.clone())); }
            }
        } else { out.push(("value".into(), v.clone())); }
    }
    fn tree(v: &[Value]) -> Vec<TreeNode> { v.iter().map(|x| TreeNode { label: format!("{} {}", x["kind"].as_str().unwrap_or(""), x["name"].as_str().unwrap_or("")), size: 1.0, color: 0.0, at: Some(Location { id: None, path: x["path"].as_str().unwrap_or("").into(), line: x["line"].as_u64().unwrap_or(0) as u32 }), children: x["children"].as_array().map(|c| tree(c)).unwrap_or_default() }).collect() }
    if title == "outline" { return Report::new(title, Shape::Tree { root: TreeNode { label: title.into(), size: 0.0, color: 0.0, at: None, children: tree(d.as_array().map(|a| a.as_slice()).unwrap_or(&[])) } }); }
    let (mut cols, mut all): (Vec<String>, Vec<Vec<(String, Value)>>) = Default::default();
    for r in rows { let mut o = vec![]; flat(r, "", &mut o); for (k, _) in &o { if !cols.contains(k) { cols.push(k.clone()); } } all.push(o); }
    // What something is and where stands before all that is known of it.
    const FIRST: [&str; 8] = ["commit", "change", "kind", "name", "old_name", "path", "old_path", "line"];
    cols.sort_by_key(|c| FIRST.iter().position(|f| f == c).unwrap_or(FIRST.len()));
    let rows = all.into_iter().map(|o| cols.iter().map(|c| o.iter().find(|x| x.0 == *c).map_or(Value::Null, |x| x.1.clone())).collect()).collect();
    Report::new(title, Shape::Table { columns: cols, rows })
}
