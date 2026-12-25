//! In-memory stores: the reference implementation of every port.

use aperture_model::*;
use aperture_store_api::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, RwLock};

/// The graph of [`aperture_model`] itself.
#[derive(Default)]
pub struct MemoryGraph(RwLock<CodeGraph>);
/// Loose rows with which the graph is written anew.
const LOOSE: usize = 50_000;
impl GraphStore for MemoryGraph {
    fn capabilities(&self) -> GraphCapabilities { GraphCapabilities { name: "memory", persistent: false, remote: false, raw_dialect: None, at_hand: true } }
    fn fill(&self, files: &mut dyn Iterator<Item = Batch>) -> Result<()> {
        *self.0.write().unwrap() = sheet::Sheet::write(&sheet::InMemory, files)?.into();
        Ok(())
    }
    fn apply(&self, d: &GraphDelta) -> Result<()> {
        let mut g = self.0.write().unwrap();
        g.apply(d);
        if g.loose() > LOOSE.max(g.settled() / 8) { *g = g.write(&sheet::InMemory)?.into(); }
        Ok(())
    }
    fn graph(&self) -> Result<CodeGraph> { Ok(self.0.read().unwrap().clone()) }
    fn nodes(&self, q: &NodeQuery) -> Result<Vec<NodeRow>> { Ok(answer::nodes(&self.0.read().unwrap(), q)) }
    fn edges(&self, q: &EdgeQuery) -> Result<Vec<EdgeRow>> { Ok(answer::edges(&self.0.read().unwrap(), q)) }
    fn edges_of_file(&self, path: &str) -> Result<Vec<EdgeRow>> { Ok(self.0.read().unwrap().written_in(path).map(|e| e.row()).collect()) }
    fn all_edges(&self) -> Result<Vec<EdgeRow>> { Ok(self.0.read().unwrap().all_edges().map(|e| e.row()).collect()) }
    fn clear(&self) -> Result<()> { *self.0.write().unwrap() = CodeGraph::default(); Ok(()) }
}

/// A small BM25 index.
#[derive(Default)]
pub struct MemoryText(RwLock<TextState>);
#[derive(Default)]
struct TextState {
    docs: FxHashMap<NodeId, (NodeKind, FxHashMap<String, u32>, u32)>,
    postings: FxHashMap<String, FxHashSet<NodeId>>,
    total: u64,
}
impl TextState {
    fn remove(&mut self, id: NodeId) {
        if let Some((_, tf, len)) = self.docs.remove(&id) {
            self.total -= len as u64;
            for t in tf.keys() {
                if let Some(p) = self.postings.get_mut(t) { p.remove(&id); }
            }
        }
    }
}
impl TextIndex for MemoryText {
    fn update(&self, remove: &[NodeId], add: &[TextDoc]) -> Result<()> {
        let mut s = self.0.write().unwrap();
        remove.iter().for_each(|i| s.remove(*i));
        for d in add {
            s.remove(d.id);
            let mut tf: FxHashMap<String, u32> = FxHashMap::default();
            for t in names::terms(&d.name) { *tf.entry(t).or_default() += 3; }
            for t in names::terms(&d.body) { *tf.entry(t).or_default() += 1; }
            let len = tf.values().sum();
            s.total += len as u64;
            for t in tf.keys() { s.postings.entry(t.clone()).or_default().insert(d.id); }
            s.docs.insert(d.id, (d.kind, tf, len));
        }
        Ok(())
    }
    fn search(&self, query: &str, kinds: &[NodeKind], limit: usize) -> Result<Vec<TextHit>> {
        let s = self.0.read().unwrap();
        let n = s.docs.len().max(1) as f32;
        let avg = (s.total as f32 / n).max(1.0);
        let mut scores: FxHashMap<NodeId, f32> = FxHashMap::default();
        let terms: BTreeSet<String> = names::terms(query).into_iter().collect();
        for t in terms {
            let Some(p) = s.postings.get(&t) else { continue };
            let idf = (1.0 + (n - p.len() as f32 + 0.5) / (p.len() as f32 + 0.5)).ln();
            for id in p {
                let (k, tf, len) = &s.docs[id];
                if kinds.is_empty() || kinds.contains(k) {
                    let f = tf[&t] as f32;
                    *scores.entry(*id).or_default() += idf * f * 2.2 / (f + 1.2 * (0.25 + 0.75 * *len as f32 / avg));
                }
            }
        }
        let mut hits: Vec<TextHit> = scores.into_iter().map(|(id, score)| TextHit { id, score }).collect();
        hits.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.id.cmp(&b.id)));
        hits.truncate(limit);
        Ok(hits)
    }
    fn clear(&self) -> Result<()> {
        *self.0.write().unwrap() = TextState::default();
        Ok(())
    }
}

#[derive(Default)]
pub struct MemoryFacts { facts: RwLock<FxHashMap<FactKey, Vec<u8>>>, meta: RwLock<FxHashMap<String, Vec<u8>>> }
impl FactStore for MemoryFacts {
    fn get_many(&self, keys: &[FactKey]) -> Result<Vec<Option<Vec<u8>>>> {
        let f = self.facts.read().unwrap();
        Ok(keys.iter().map(|k| f.get(k).cloned()).collect())
    }
    fn put_many(&self, items: &[(FactKey, Vec<u8>)]) -> Result<()> {
        self.facts.write().unwrap().extend(items.iter().cloned());
        Ok(())
    }
    fn meta(&self, name: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.meta.read().unwrap().get(name).cloned())
    }
    fn set_meta(&self, items: &[(&str, &[u8])]) -> Result<()> {
        self.meta.write().unwrap().extend(items.iter().map(|(k, v)| (k.to_string(), v.to_vec())));
        Ok(())
    }
    fn retain(&self, keep: &dyn Fn(&FactKey) -> bool) -> Result<usize> {
        let mut f = self.facts.write().unwrap();
        let before = f.len();
        f.retain(|k, _| keep(k));
        Ok(before - f.len())
    }
}

#[derive(Default)]
pub struct MemoryMetrics(RwLock<BTreeMap<(String, String), BTreeMap<i64, f64>>>);
impl MetricStore for MemoryMetrics {
    fn write(&self, points: &[MetricPoint]) -> Result<()> {
        let mut m = self.0.write().unwrap();
        for p in points {
            m.entry((p.metric.clone(), p.series.clone())).or_default().insert(p.time, p.value);
        }
        Ok(())
    }
    fn series(&self, metric: &str, series: &str) -> Result<Vec<(i64, f64)>> {
        Ok(self.0.read().unwrap().get(&(metric.into(), series.into())).map(|s| s.iter().map(|(t, v)| (*t, *v)).collect()).unwrap_or_default())
    }
    fn scan(&self, metric: &str, from: i64, to: i64) -> Result<Vec<(String, Vec<(i64, f64)>)>> {
        if from >= to { return Ok(vec![]); }
        Ok(self.0.read().unwrap().iter().filter(|((m, _), _)| m == metric)
            .map(|((_, s), pts)| (s.clone(), pts.range(from..to).map(|(t, v)| (*t, *v)).collect::<Vec<_>>()))
            .filter(|(_, p)| !p.is_empty()).collect())
    }
    fn clear(&self) -> Result<()> {
        self.0.write().unwrap().clear();
        Ok(())
    }
}

#[derive(Default)]
pub struct MemoryAnnotations(Mutex<BTreeMap<String, Annotation>>);
impl AnnotationLog for MemoryAnnotations {
    fn append(&self, e: &AnnotationEntry) -> Result<()> {
        let mut m = self.0.lock().unwrap();
        match e {
            AnnotationEntry::Put(a) => { m.insert(a.id.clone(), a.clone()); }
            AnnotationEntry::Remove { id } => { m.remove(id); }
        }
        Ok(())
    }
    fn load(&self) -> Result<Vec<Annotation>> {
        Ok(self.0.lock().unwrap().values().cloned().collect())
    }
}
