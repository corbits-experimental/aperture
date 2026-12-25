//! Ranking that does not show how the index is cut into pieces. That changes
//! with how much was in memory and which pieces were merged, and with it the
//! last digits of a score and which of two equals comes first.

use tantivy::collector::sort_key::NaturalComparator;
use tantivy::collector::{SegmentSortKeyComputer, SortKeyComputer};
use tantivy::columnar::Column;
use tantivy::query::Bm25StatisticsProvider;
use tantivy::schema::Field;
use tantivy::{DocId, Score, Searcher, SegmentReader, Term};

/// By score, to a thousandth, then by the number in this field, smallest first.
pub struct ByScoreThen(pub &'static str);
pub struct OfPiece(Column<u64>);
/// The score in thousandths, and all ones less the number.
pub type Key = (u32, u64);
impl SortKeyComputer for ByScoreThen {
    type SortKey = Key;
    type Child = OfPiece;
    type Comparator = NaturalComparator;
    fn requires_scoring(&self) -> bool { true }
    fn segment_sort_key_computer(&self, r: &SegmentReader) -> tantivy::Result<OfPiece> { Ok(OfPiece(r.fast_fields().u64(self.0)?)) }
}
impl SegmentSortKeyComputer for OfPiece {
    type SortKey = Key;
    type SegmentSortKey = Key;
    type SegmentComparator = NaturalComparator;
    #[inline]
    fn segment_sort_key(&mut self, doc: DocId, score: Score) -> Key { ((score * 1e3).round() as u32, !self.0.first(doc).unwrap_or(u64::MAX)) }
    fn convert_segment_sort_key(&self, k: Key) -> Key { k }
}

/// Merging estimates the words of a piece anew, which is off by a few in a
/// million. Three digits of their number are enough for an average.
pub struct Counts<'a>(pub &'a Searcher);
impl Bm25StatisticsProvider for Counts<'_> {
    fn total_num_tokens(&self, f: Field) -> tantivy::Result<u64> {
        let n = Bm25StatisticsProvider::total_num_tokens(self.0, f)?;
        let unit = 10u64.pow(n.checked_ilog10().unwrap_or(0).saturating_sub(2));
        Ok((n + unit / 2) / unit * unit)
    }
    fn total_num_docs(&self) -> tantivy::Result<u64> { Bm25StatisticsProvider::total_num_docs(self.0) }
    fn doc_freq(&self, t: &Term) -> tantivy::Result<u64> { Bm25StatisticsProvider::doc_freq(self.0, t) }
}
