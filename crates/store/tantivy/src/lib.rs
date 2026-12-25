//! Ranked text search on Tantivy with an identifier-aware tokenizer.

mod directory;
mod steady;

use aperture_model::*;
use aperture_store_api::*;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use steady::{ByScoreThen, Counts};
use tantivy::collector::TopDocs;
use tantivy::query::{BooleanQuery, BoostQuery, Occur, Query, TermQuery};
use tantivy::schema::*;
use tantivy::tokenizer::{TextAnalyzer, Token, TokenStream, Tokenizer};
use tantivy::indexer::UserOperation;
use tantivy::{Index, IndexReader, IndexWriter, ReloadPolicy, TantivyDocument, Term};

fn err(e: impl std::fmt::Display) -> Error {
    Error::backend("text index", e)
}

#[derive(Clone, Default)]
struct Identifiers;
struct Stream { terms: names::Terms, next: usize, token: Token }
impl Tokenizer for Identifiers {
    type TokenStream<'a> = Stream;
    fn token_stream<'a>(&'a mut self, text: &'a str) -> Stream {
        Stream { terms: names::Terms::of(text), next: 0, token: Token { position_length: 1, ..Token::default() } }
    }
}
impl TokenStream for Stream {
    fn advance(&mut self) -> bool {
        while let Some(t) = self.terms.get(self.next) {
            self.next += 1;
            // Very long tokens are data, not names, and Tantivy rejects them.
            if t.len() > 200 { continue; }
            self.token.text.clear();
            self.token.text.push_str(t);
            self.token.position = self.token.position.wrapping_add(1);
            return true;
        }
        false
    }
    fn token(&self) -> &Token { &self.token }
    fn token_mut(&mut self) -> &mut Token { &mut self.token }
}

/// Bytes that documents may take up while they wait.
struct Room { most: usize, used: Mutex<usize>, freed: Condvar }
impl Room {
    /// One that is larger than all the room comes in alone.
    fn take(&self, n: usize) { *self.freed.wait_while(self.used.lock().unwrap(), |u| *u > 0 && *u + n > self.most).unwrap() += n; }
}
struct Waiting { document: TantivyDocument, size: usize, room: Arc<Room> }
impl Drop for Waiting { fn drop(&mut self) { *self.room.used.lock().unwrap() -= self.size; self.room.freed.notify_all(); } }
impl Document for Waiting {
    type Value<'a> = <TantivyDocument as Document>::Value<'a>;
    type FieldsValuesIter<'a> = <TantivyDocument as Document>::FieldsValuesIter<'a>;
    fn iter_fields_and_values(&self) -> Self::FieldsValuesIter<'_> { self.document.iter_fields_and_values() }
    fn into_tantivy_document(mut self) -> TantivyDocument { std::mem::take(&mut self.document) }
}

pub struct TantivyText {
    writer: Mutex<IndexWriter<Waiting>>,
    room: Arc<Room>,
    reader: IndexReader,
    id: Field,
    kind: Field,
    name: Field,
    body: Field,
}
/// Of the memory: for what is indexed but not yet written, and for documents
/// that wait to be. Tantivy itself counts waiting ones, whatever their size.
const WRITING: u64 = 24;
const WAITING: u64 = 4;
/// Memory with which another writing thread is worth it. No less will do.
const THREAD: usize = 20_000_000;
impl TantivyText {
    pub fn open(dir: &Path, limits: &Limits) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let mut b = Schema::builder();
        let id = b.add_u64_field("id", INDEXED | STORED | FAST);
        let kind = b.add_u64_field("kind", INDEXED);
        let text = TextOptions::default().set_indexing_options(
            TextFieldIndexing::default().set_tokenizer("identifiers").set_index_option(IndexRecordOption::WithFreqs));
        let name = b.add_text_field("name", text.clone());
        let body = b.add_text_field("body", text);
        let schema = b.build();
        let mmap = directory::Quick::open(dir).map_err(err)?;
        let index = Index::open_or_create(mmap, schema).map_err(err)?;
        index.tokenizers().register("identifiers", TextAnalyzer::builder(Identifiers).build());
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).min(limits.share(WRITING) / THREAD).clamp(1, 12);
        let writer = index.writer_with_num_threads(threads, (limits.share(WRITING) / threads).clamp(THREAD, 1_000_000_000) * threads).map_err(err)?;
        let reader = index.reader_builder().reload_policy(ReloadPolicy::Manual).try_into().map_err(err)?;
        Ok(TantivyText { writer: Mutex::new(writer), room: Arc::new(Room { most: limits.share(WAITING), used: Default::default(), freed: Default::default() }), reader, id, kind, name, body })
    }
    /// Hand documents to the writing threads, once there is room for them all.
    fn add<'d>(&self, w: &IndexWriter<Waiting>, docs: impl Iterator<Item = &'d TextDoc> + Clone) -> Result<()> {
        let size = |d: &TextDoc| 200 + d.name.len() + d.body.len();
        self.room.take(docs.clone().map(size).sum());
        let all: Vec<_> = docs.map(|d| UserOperation::Add(Waiting { document: self.document(d), size: size(d), room: self.room.clone() })).collect();
        w.run(all).map(|_| ()).map_err(err)
    }
    fn document(&self, d: &TextDoc) -> TantivyDocument {
        let mut t = TantivyDocument::default();
        t.add_u64(self.id, d.id.0);
        t.add_u64(self.kind, d.kind as u64);
        t.add_text(self.name, &d.name);
        t.add_text(self.body, &d.body);
        t
    }
}
impl TextIndex for TantivyText {
    fn fill(&self, docs: &mut dyn Iterator<Item = Vec<TextDoc>>) -> Result<()> {
        let mut w = self.writer.lock().unwrap();
        w.delete_all_documents().map_err(err)?;
        for part in docs {
            let _trace = tracing::info_span!("index text").entered();
            // Handing over one by one would cost more than the work itself.
            for d in part.chunks(64) { self.add(&w, d.iter())?; }
        }
        let _trace = tracing::info_span!("commit text").entered();
        w.commit().map_err(err)?;
        self.reader.reload().map_err(err)
    }
    fn update(&self, remove: &[NodeId], add: &[TextDoc]) -> Result<()> {
        if remove.is_empty() && add.is_empty() {
            return Ok(());
        }
        let mut w = self.writer.lock().unwrap();
        for i in remove.iter().copied().chain(add.iter().map(|d| d.id)) {
            w.delete_term(Term::from_field_u64(self.id, i.0));
        }
        // The last copy of a repeated id wins, as it would in a map.
        let mut last = std::collections::HashMap::new();
        for d in add {
            last.insert(d.id, d);
        }
        let last: Vec<&TextDoc> = last.into_values().collect();
        for d in last.chunks(64) { self.add(&w, d.iter().copied())?; }
        w.commit().map_err(err)?;
        self.reader.reload().map_err(err)
    }
    fn search(&self, query: &str, kinds: &[NodeKind], limit: usize) -> Result<Vec<TextHit>> {
        let mut terms = names::terms(query);
        terms.sort();
        terms.dedup();
        if terms.is_empty() || limit == 0 {
            return Ok(vec![]);
        }
        let mut any: Vec<(Occur, Box<dyn Query>)> = Vec::new();
        for t in &terms {
            for (f, boost) in [(self.name, 3.0), (self.body, 1.0)] {
                let q = TermQuery::new(Term::from_field_text(f, t), IndexRecordOption::WithFreqs);
                any.push((Occur::Should, Box::new(BoostQuery::new(Box::new(q), boost))));
            }
        }
        let mut all: Vec<(Occur, Box<dyn Query>)> = vec![(Occur::Must, Box::new(BooleanQuery::new(any)))];
        if !kinds.is_empty() {
            let k = kinds.iter().map(|k| {
                let q = TermQuery::new(Term::from_field_u64(self.kind, *k as u64), IndexRecordOption::Basic);
                (Occur::Should, Box::new(q) as Box<dyn Query>)
            }).collect();
            all.push((Occur::Must, Box::new(BoostQuery::new(Box::new(BooleanQuery::new(k)), 0.0))));
        }
        let s = self.reader.searcher();
        let hits = s.search_with_statistics_provider(&BooleanQuery::new(all), &TopDocs::with_limit(limit).order_by(ByScoreThen("id")), &Counts(&s)).map_err(err)?;
        Ok(hits.into_iter().map(|((score, id), _)| TextHit { id: NodeId(!id), score: score as f32 / 1e3 }).collect())
    }
    fn clear(&self) -> Result<()> {
        let mut w = self.writer.lock().unwrap();
        w.delete_all_documents().map_err(err)?;
        w.commit().map_err(err)?;
        self.reader.reload().map_err(err)
    }
}
