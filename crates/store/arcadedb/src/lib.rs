//! Graph and text on an ArcadeDB server, over HTTP.
//!
//! Each index has two databases of its own, so emptying one is dropping it.
//! Positions and hashes keep the short column names of the Ladybug store, so
//! raw queries carry over.

mod graph;
mod text;
pub use graph::ArcadeGraph;
pub use text::ArcadeText;

use aperture_model::*;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::io::Read;
use std::time::Duration;
use ureq::{Agent, SendBody};

pub(crate) fn err(e: impl std::fmt::Display) -> Error { Error::backend("arcadedb", e) }
/// Rows in one statement: large enough to be quick, small enough for a server
/// with little memory.
pub(crate) const ROWS: Limit = Limit::new("server_rows", 5_000, "Rows in one request to an ArcadeDB server; answers have up to four times as many.").within(1, 1_000_000);
// The server refuses requests above 100 MB, by cutting the connection.
const BYTES: Limit = Limit::new("server_kb", 4_000, "Size of one request to an ArcadeDB server; up to eight times that when an index is loaded.").within(10, 12_000);
pub const LIMITS: &[&Limit] = &[&ROWS, &BYTES];
/// Call `f` with some rows at a time, bounded in number and size.
pub(crate) fn parts(most: (usize, usize), rows: impl Iterator<Item = Value>, mut f: impl FnMut(Vec<Value>) -> Result<()>) -> Result<()> {
    let (mut v, mut size) = (vec![], 0);
    for r in rows {
        size += r.to_string().len();
        v.push(r);
        if v.len() == most.0 || size > most.1 { f(std::mem::take(&mut v))?; size = 0; }
    }
    if v.is_empty() { Ok(()) } else { f(v) }
}

/// Where the server is and how to sign in.
#[derive(Clone)]
pub struct Server { agent: Agent, url: String, auth: String, /// Rows and bytes of a request.
    pub(crate) most: (usize, usize) }
impl Server {
    fn most(l: &Limits) -> (usize, usize) { (l.size(&ROWS), l.size(&BYTES) * 1_000) }
    pub fn limited(self, l: &Limits) -> Server { Server { most: Server::most(l), ..self } }
    pub fn new(url: &str, user: &str, password: &str) -> Result<Self> {
        let url = url.trim_end_matches('/');
        let bad = |m: &str| Err(Error::invalid(format!("the ArcadeDB address {m}")));
        let Some((scheme, rest)) = url.split_once("://") else { return bad("must look like http://127.0.0.1:2480") };
        if rest.is_empty() || rest.contains(['/', '@', '?', '#', ' ']) { return bad("must be a scheme, host and port only") }
        let host = match rest.strip_prefix('[') { Some(r) => r.split(']').next().unwrap_or(""), None => rest.split(':').next().unwrap_or("") };
        let here = host == "localhost" || host.parse::<std::net::IpAddr>().is_ok_and(|a| a.is_loopback());
        match scheme { "https" => {} "http" if here => {} "http" => return bad("must use https unless the server is on this machine, because the password goes with every request"), _ => return bad("must start with http:// or https://") }
        // A redirect could carry the password elsewhere.
        let agent = Agent::config_builder().http_status_as_error(false).max_redirects(0).timeout_connect(Some(Duration::from_secs(5))).build().into();
        Ok(Server { most: Server::most(&Limits::default()), agent, url: url.into(), auth: format!("Basic {}", base64(format!("{user}:{password}").as_bytes())) })
    }
    /// From `APERTURE_ARCADEDB_URL`, `_USER` and `_PASSWORD`. Never from a
    /// project's own configuration: a cloned repository could name any server.
    pub fn from_env() -> Result<Self> {
        let get = |k: &str| std::env::var(format!("APERTURE_ARCADEDB_{k}")).ok().filter(|v| !v.is_empty());
        let (Some(u), Some(p)) = (get("URL"), get("PASSWORD")) else { return Err(Error::invalid("the arcadedb store needs APERTURE_ARCADEDB_URL and APERTURE_ARCADEDB_PASSWORD in the environment")) };
        Self::new(&u, get("USER").as_deref().unwrap_or("root"), &p)
    }
    /// The body of an answer, if it says all went well.
    fn send(&self, path: &str, session: Option<&str>, kind: &str, body: SendBody) -> Result<(Option<String>, Box<dyn Read>)> {
        let mut r = self.agent.post(format!("{}/api/v1/{path}", self.url)).header("Authorization", &self.auth).header("Content-Type", kind);
        if let Some(s) = session { r = r.header("arcadedb-session-id", s); }
        // Not a damaged index: nothing may be thrown away because of it.
        let a = r.send(body).map_err(|e| Error::Unsupported(format!("cannot talk to ArcadeDB at {}: {e}", self.url)))?;
        let (status, session) = (a.status(), a.headers().get("arcadedb-session-id").and_then(|v| v.to_str().ok()).map(String::from));
        let mut b = a.into_body().into_with_config().limit(u64::MAX).reader();
        if status.is_success() { return Ok((session, Box::new(b))); }
        let mut t = String::new();
        let _ = b.by_ref().take(100_000).read_to_string(&mut t);
        let v: Value = serde_json::from_str(&t).unwrap_or_default();
        let say = v["detail"].as_str().or(v["error"].as_str()).unwrap_or("no reason given");
        Err(match status.as_u16() { 401 | 403 => Error::invalid(format!("ArcadeDB refused the sign-in: {say}")), 400 => Error::invalid(format!("ArcadeDB: {say}")), s => err(format!("{s}: {say}")) })
    }
    fn json(&self, path: &str, session: Option<&str>, v: &Value) -> Result<(Option<String>, Box<dyn Read>)> { self.send(path, session, "application/json", SendBody::from_owned_reader(std::io::Cursor::new(v.to_string()))) }
    fn server(&self, command: String) -> Result<()> { self.json("server", None, &json!({ "command": command })).map(|_| ()) }
    fn exists(&self, db: &str) -> Result<bool> {
        #[derive(Deserialize)] struct A { result: Vec<String> }
        let a: A = serde_json::from_reader(self.json("server", None, &json!({ "command": "list databases" }))?.1).map_err(err)?;
        Ok(a.result.iter().any(|d| d == db))
    }
    /// Remove both databases of an index.
    pub fn destroy(&self, name: &str) -> Result<()> {
        for d in [format!("{name}_graph"), format!("{name}_text")] { if self.exists(&d)? { self.server(format!("drop database {d}"))?; } }
        Ok(())
    }
}

pub(crate) struct Db { server: Server, pub name: String, schema: &'static [&'static str] }
#[derive(Deserialize)]
struct Answer<T> { result: Vec<T>, #[serde(default)] truncated: bool }
impl Db {
    pub fn most(&self) -> (usize, usize) { self.server.most }
    /// `new`: this index was never written before. Otherwise a database that
    /// is gone means that the rest of the index is wrong too.
    fn open(server: &Server, name: String, schema: &'static [&'static str], new: bool) -> Result<Self> {
        let d = Db { server: server.clone(), name, schema };
        // A server in trouble is no reason to throw the index away.
        match (server.exists(&d.name).map_err(|e| match e { Error::Backend { message, .. } => Error::Unsupported(message), e => e })?, new) { (true, false) => {} (false, false) => return Err(err("the database is gone")), _ => d.reset()? }
        Ok(d)
    }
    pub fn reset(&self) -> Result<()> {
        if self.server.exists(&self.name)? { self.server.server(format!("drop database {}", self.name))?; }
        self.server.server(format!("create database {}", self.name))?;
        self.schema.iter().try_for_each(|q| self.run(None, "sql", q, json!({})))
    }
    /// A statement whose answer does not matter.
    pub fn run(&self, session: Option<&str>, language: &str, q: &str, params: Value) -> Result<()> {
        self.server.json(&format!("command/{}", self.name), session, &json!({ "language": language, "command": q, "params": params })).map(|_| ())
    }
    /// The server itself refuses anything here that would write.
    pub fn rows<T: DeserializeOwned>(&self, language: &str, q: &str, params: Value) -> Result<Vec<T>> {
        // Without a limit the server stops at 20,000 rows.
        let (_, body) = self.server.json(&format!("query/{}", self.name), None, &json!({ "language": language, "command": q, "params": params, "limit": -1 }))?;
        let a: Answer<T> = serde_json::from_reader(std::io::BufReader::with_capacity(1 << 16, body)).map_err(err)?;
        if a.truncated { return Err(err("the answer was cut short")); }
        Ok(a.result)
    }
    /// Every row of a type that passes `filter`, a page at a time: the server
    /// holds a whole answer in memory and refuses one that is too large.
    pub fn all<T: DeserializeOwned>(&self, columns: &str, from: &str, filter: &str, params: &Value, mut f: impl FnMut(T)) -> Result<()> {
        #[derive(Deserialize)] struct At<T> { rid: String, #[serde(flatten)] row: T }
        let place = |r: &str| -> Option<(i64, i64)> { let (a, b) = r.strip_prefix('#')?.split_once(':')?; Some((a.parse().ok()?, b.parse().ok()?)) };
        let (mut last, page) = ((-1, -1), 4 * self.most().0);
        loop {
            let v: Vec<At<T>> = self.rows("sql", &format!("SELECT @rid AS rid, {columns} FROM {from} WHERE @rid > #{}:{}{filter} LIMIT {page}", last.0, last.1), params.clone())?;
            let n = v.len();
            for r in v {
                let at = place(&r.rid).filter(|p| *p > last).ok_or_else(|| err("rows did not come in order"))?;
                last = at;
                f(r.row);
            }
            if n < page { return Ok(()); }
        }
    }
    /// The quick way in, for an empty database: one JSON object per line.
    pub fn batches(&self, rows: impl Iterator<Item = Value>) -> Result<()> {
        let send = |b: Vec<u8>| if b.is_empty() { Ok(()) } else { self.server.send(&format!("batch/{}", self.name), None, "application/x-ndjson", SendBody::from_owned_reader(std::io::Cursor::new(b))).map(|_| ()) };
        let mut b = vec![];
        for r in rows {
            serde_json::to_writer(&mut b, &r).map_err(err)?;
            b.push(b'\n');
            if b.len() > 8 * self.most().1 { send(std::mem::take(&mut b))?; }
        }
        send(b)
    }
    /// All or nothing.
    pub fn transaction(&self, f: impl FnOnce(&str) -> Result<()>) -> Result<()> {
        let s = self.server.json(&format!("begin/{}", self.name), None, &json!({}))?.0.ok_or_else(|| err("no session was opened"))?;
        let end = |how: &str| self.server.json(&format!("{how}/{}", self.name), Some(&s), &json!({})).map(|_| ());
        match f(&s) { Ok(()) => end("commit"), Err(e) => { let _ = end("rollback"); Err(e) } }
    }
}

fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    b.chunks(3).flat_map(|c| {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        (0..4).map(move |i| if i <= c.len() { A[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' })
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sign_in_goes_only_where_it_should() {
        assert_eq!(["", "f", "fo", "foo", "foob"].map(|s| base64(s.as_bytes())), ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]);
        for ok in ["http://127.0.0.1:2480", "http://localhost:2480/", "http://[::1]:2480", "https://db.example.com"] { assert!(Server::new(ok, "u", "p").is_ok(), "{ok}"); }
        for bad in ["http://db.example.com:2480", "http://127.0.0.1.evil.com", "http://localhost@evil.com", "ftp://localhost", "localhost:2480", "https://", "https://a/b", "http://localhost.evil.com"] { assert!(Server::new(bad, "u", "p").is_err(), "{bad}"); }
    }
}
