//! Storage ports. Typed operations only: no query language crosses this line
//! except through the optional, read-only `raw` escape hatch.
//!
//! The traits are synchronous. Local backends are synchronous anyway, and an
//! async core would force a runtime on every embedder.

pub mod answer;
pub use answer::rows_of;

use aperture_model::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct GraphCapabilities {
    pub name: &'static str,
    pub persistent: bool,
    pub remote: bool,
    pub raw_dialect: Option<&'static str>,
    /// [`GraphStore::graph`] costs next to nothing.
    pub at_hand: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeQuery {
    pub ids: Option<Vec<NodeId>>,
    pub kind: Option<NodeKind>,
    pub name: Option<String>,
    /// Lowercase ASCII text that the qualified name must contain, ignoring case.
    pub contains: Option<String>,
    pub paths: Option<Vec<String>>,
    pub limit: Option<usize>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction { Out, In }
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeQuery {
    pub of: Vec<NodeId>,
    pub direction: Direction,
    /// Empty means every kind.
    pub kinds: Vec<EdgeKind>,
    pub best_only: bool,
}

/// Rows of some files. The text index may read them at the same time.
pub type Batch = std::sync::Arc<Vec<FileRows>>;

/// Nodes and edges. Results are unordered; callers sort.
/// Where what is needed again and again, but not all of it all the time, waits.
pub trait Aside: Send + Sync {
    /// Gone once no one has it any more.
    fn keep(&self, words: Vec<u32>) -> Result<sheet::Bytes>;
}
/// In memory.
pub struct AtHand;
impl Aside for AtHand { fn keep(&self, words: Vec<u32>) -> Result<sheet::Bytes> { Ok(std::sync::Arc::new(words)) } }

pub trait GraphStore: Send + Sync {
    fn capabilities(&self) -> GraphCapabilities;
    /// Replace everything. Files come once each, in the order of their paths,
    /// and need not all be in memory at once. Edges whose endpoints are
    /// missing are ignored.
    fn fill(&self, files: &mut dyn Iterator<Item = Batch>) -> Result<()>;
    /// Apply atomically. Applying the same delta twice changes nothing.
    fn apply(&self, delta: &GraphDelta) -> Result<()>;
    /// The whole graph, for algorithms.
    fn graph(&self) -> Result<CodeGraph> { Ok(CodeGraph::new(self.nodes(&NodeQuery::default())?, self.all_edges()?)) }
    fn nodes(&self, q: &NodeQuery) -> Result<Vec<NodeRow>>;
    fn edges(&self, q: &EdgeQuery) -> Result<Vec<EdgeRow>>;
    fn edges_of_file(&self, path: &str) -> Result<Vec<EdgeRow>>;
    fn all_edges(&self) -> Result<Vec<EdgeRow>>;
    fn clear(&self) -> Result<()>;
    fn raw(&self, _query: &str) -> Result<(Vec<String>, Vec<Vec<serde_json::Value>>)> {
        Err(Error::Unsupported("raw queries on this graph store".into()))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextDoc {
    pub id: NodeId,
    pub kind: NodeKind,
    pub path: String,
    pub name: String,
    pub body: String,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TextHit { pub id: NodeId, pub score: f32 }

/// Ranked search over identifiers and prose.
pub trait TextIndex: Send + Sync {
    /// Replace everything. The documents need not all be in memory at once.
    fn fill(&self, docs: &mut dyn Iterator<Item = Vec<TextDoc>>) -> Result<()> {
        self.clear()?;
        for d in docs { self.update(&[], &d)?; }
        Ok(())
    }
    /// Remove, then add, in one commit.
    fn update(&self, remove: &[NodeId], add: &[TextDoc]) -> Result<()>;
    fn search(&self, query: &str, kinds: &[NodeKind], limit: usize) -> Result<Vec<TextHit>>;
    fn clear(&self) -> Result<()>;
}

/// A content-addressed cache plus small named records. Values are opaque bytes.
pub trait FactStore: Send + Sync {
    fn get_many(&self, keys: &[FactKey]) -> Result<Vec<Option<Vec<u8>>>>;
    fn put_many(&self, items: &[(FactKey, Vec<u8>)]) -> Result<()>;
    fn meta(&self, name: &str) -> Result<Option<Vec<u8>>>;
    fn set_meta(&self, items: &[(&str, &[u8])]) -> Result<()>;
    /// Drop facts for which `keep` is false; returns how many went.
    fn retain(&self, keep: &dyn Fn(&FactKey) -> bool) -> Result<usize>;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FactKey {
    pub blob: BlobId,
    /// Hash of the extractor's name, version and options.
    pub extractor: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MetricPoint { pub metric: String, pub series: String, pub time: i64, pub value: f64 }

/// Numbers over history. `time` is a position in first-parent order, not a
/// wall-clock time: commits share timestamps and may go backwards.
pub trait MetricStore: Send + Sync {
    /// Rewriting a point with the same metric, series and time replaces it.
    fn write(&self, points: &[MetricPoint]) -> Result<()>;
    fn series(&self, metric: &str, series: &str) -> Result<Vec<(i64, f64)>>;
    /// Every series of a metric within `[from, to)`.
    fn scan(&self, metric: &str, from: i64, to: i64) -> Result<Vec<(String, Vec<(i64, f64)>)>>;
    fn clear(&self) -> Result<()>;
}

/// Durable, append-only knowledge. This is source data, never a cache.
pub trait AnnotationLog: Send + Sync {
    fn append(&self, entry: &AnnotationEntry) -> Result<()>;
    fn load(&self) -> Result<Vec<Annotation>>;
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum AnnotationEntry {
    Put(Annotation),
    Remove { id: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commit {
    pub id: String,
    pub author: String,
    pub time: i64,
    pub summary: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind { Added, Modified, Deleted, Renamed }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    pub kind: ChangeKind,
    pub path: String,
    pub old_path: Option<String>,
    pub old_blob: Option<BlobId>,
    pub new_blob: Option<BlobId>,
    /// Of a merge that differs from all that it joins: the file as the parents
    /// after the first had it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub others: Vec<BlobId>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitChanges { pub commit: Commit, pub merge: bool, pub changes: Vec<FileChange> }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlameLine { pub commit: String, pub author: String, pub time: i64, pub line: u32 }

/// Neighbouring lines that differ, as `(first line, count)`; a count of zero
/// is a place between lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk { pub path: String, pub old_path: String, pub old: (u32, u32), pub new: (u32, u32) }
/// Lines added and deleted in one file by one commit; zero for binary files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineCount { pub path: String, pub added: u32, pub deleted: u32 }

/// Version history. `None` as the newer side is the working tree.
pub trait Vcs: Send + Sync {
    fn head(&self) -> Result<Option<String>>;
    /// Were older commits left out when the repository was copied here?
    fn cut_off(&self) -> bool { false }
    /// Number of commits before `rev` in its first-parent history.
    fn position(&self, rev: &str) -> Result<i64>;
    /// First-parent history, newest first, with renames detected. A merge
    /// carries the author and the title of the work it brought in.
    fn history(&self, rev: &str, limit: usize) -> Result<Vec<CommitChanges>>;
    /// Every commit that led to `rev`, on whatever branch it was made, newest
    /// first, with renames detected. A merge has only the files that are in it
    /// as in none of its parents.
    fn commits(&self, rev: &str, limit: usize) -> Result<Vec<CommitChanges>>;
    /// Commits touching one file, following renames, newest first.
    fn file_history(&self, path: &str, limit: usize) -> Result<Vec<CommitChanges>>;
    fn files_at(&self, rev: &str) -> Result<Vec<(String, BlobId)>>;
    /// New blobs in the working tree are unknown; untracked files are left out.
    fn diff(&self, from: &str, to: Option<&str>) -> Result<Vec<FileChange>>;
    fn hunks(&self, from: &str, to: Option<&str>) -> Result<Vec<Hunk>>;
    /// Sizes of the same commits that `history` returns, in the same order.
    fn line_history(&self, rev: &str, limit: usize) -> Result<Vec<Vec<LineCount>>>;
    /// The commit where two lines of work parted.
    fn merge_base(&self, a: &str, b: &str) -> Result<String>;
    fn blobs(&self, ids: &[BlobId]) -> Result<Vec<Option<Vec<u8>>>>;
    /// Who last changed each line, now or as of an older commit. `mainline`
    /// names commits that `history` lists, such as the merge that brought a
    /// line in; otherwise the commit that wrote it, on whatever branch.
    fn blame(&self, rev: Option<&str>, path: &str, lines: &[(u32, u32)], mainline: bool) -> Result<Vec<BlameLine>>;
}
