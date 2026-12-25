use crate::{Db, Server, parts};
use aperture_model::*;
use aperture_store_api::*;
use rustc_hash::FxHashMap;
use serde::Deserialize;
use serde_json::json;
use std::sync::RwLock;

// Terms are split here, as for every other store; the server only counts them.
const SCHEMA: &[&str] = &[
    "CREATE DOCUMENT TYPE Doc", "CREATE PROPERTY Doc.id LONG", "CREATE PROPERTY Doc.name STRING", "CREATE PROPERTY Doc.body STRING", "CREATE INDEX ON Doc (id) UNIQUE",
    "CREATE INDEX ON Doc (name) FULL_TEXT METADATA {\"analyzer\":\"org.apache.lucene.analysis.core.WhitespaceAnalyzer\"}",
    "CREATE INDEX ON Doc (body) FULL_TEXT METADATA {\"analyzer\":\"org.apache.lucene.analysis.core.WhitespaceAnalyzer\"}",
];
/// Very long terms are data, not names.
fn terms(t: &str) -> Vec<String> { names::terms(t).into_iter().filter(|t| t.len() <= 200).collect() }

pub struct ArcadeText { db: Db, turn: RwLock<()> }
impl ArcadeText {
    pub fn open(server: &Server, name: &str, new: bool) -> Result<Self> { Ok(ArcadeText { db: Db::open(server, format!("{name}_text"), SCHEMA, new)?, turn: RwLock::new(()) }) }
}
impl TextIndex for ArcadeText {
    fn update(&self, remove: &[NodeId], add: &[TextDoc]) -> Result<()> {
        // The last copy of a repeated id wins.
        let last: FxHashMap<NodeId, &TextDoc> = add.iter().map(|d| (d.id, d)).collect();
        let gone: Vec<i64> = remove.iter().chain(last.keys()).map(|i| i.0 as i64).collect();
        if gone.is_empty() { return Ok(()); }
        let _turn = self.turn.write().unwrap();
        let docs: Vec<&TextDoc> = last.into_values().collect();
        let write = |t: Option<&str>| {
            for v in gone.chunks(self.db.most().0) { self.db.run(t, "sql", "DELETE FROM Doc WHERE id IN :ids", json!({ "ids": v }))?; }
            let rows = docs.iter().map(|d| json!({ "id": d.id.0 as i64, "kind": d.kind as u8, "name": terms(&d.name).join(" "), "body": terms(&d.body).join(" ") }));
            parts(self.db.most(), rows, |v| self.db.run(t, "sql", "INSERT INTO Doc CONTENT :rows", json!({ "rows": v })))
        };
        // A first fill as one transaction can take more memory than the
        // server has. The engine marks the index as unfinished meanwhile.
        if docs.len() > self.db.most().0 { write(None) } else { self.db.transaction(|t| write(Some(t))) }
    }
    fn search(&self, query: &str, kinds: &[NodeKind], limit: usize) -> Result<Vec<TextHit>> {
        let mut t = terms(query);
        t.sort();
        t.dedup();
        if t.is_empty() || limit == 0 { return Ok(vec![]); }
        let _turn = self.turn.read().unwrap();
        // Quoted, a term cannot be read as query syntax.
        let q = t.iter().map(|t| format!("\"{}\"", t.replace(['"', '\\'], ""))).collect::<Vec<_>>().join(" ");
        let kinds = if kinds.is_empty() { String::new() } else { format!(" AND kind IN [{}]", kinds.iter().map(|k| (*k as u8).to_string()).collect::<Vec<_>>().join(",")) };
        #[derive(Deserialize)] struct H { id: i64, score: f32 }
        let mut all: FxHashMap<i64, f32> = FxHashMap::default();
        for (f, weight) in [("name", 3.0), ("body", 1.0)] {
            for h in self.db.rows::<H>("sql", &format!("SELECT id, $score AS score FROM Doc WHERE SEARCH_INDEX('Doc[{f}]', :q) = true{kinds} ORDER BY $score DESC LIMIT {}", limit.saturating_mul(4).max(200)), json!({ "q": q }))? { *all.entry(h.id).or_default() += h.score * weight; }
        }
        let mut out: Vec<TextHit> = all.into_iter().map(|(i, score)| TextHit { id: NodeId(i as u64), score }).collect();
        out.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.id.cmp(&b.id)));
        out.truncate(limit);
        Ok(out)
    }
    fn clear(&self) -> Result<()> { let _turn = self.turn.write().unwrap(); self.db.reset() }
}
