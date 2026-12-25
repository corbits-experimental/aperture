use crate::{NodeId, Span};
use serde::{Deserialize, Serialize};

/// What an annotation is about. Carries enough description to find the target
/// again after it is renamed or moved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Target {
    Repo,
    File { path: String },
    Symbol { id: NodeId, path: String, qname: String, kind: String },
    Range { path: String, start_line: u32, end_line: u32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    pub id: String,
    pub target: Target,
    pub kind: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
    pub author: String,
    /// Unix seconds.
    pub created: i64,
    /// The target's AST hash (or content hash) when written.
    #[serde(with = "hex64")]
    pub target_hash: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Freshness { Fresh, Stale, Moved, Orphaned }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ResolvedAnnotation {
    #[serde(flatten)]
    pub annotation: Annotation,
    pub status: Freshness,
    /// Where the target is now, if it still exists.
    pub path: Option<String>,
    pub line: Option<u32>,
    pub symbol: Option<NodeId>,
    #[serde(skip)]
    pub span: Option<Span>,
}

mod hex64 {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(v: &u64, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(&format_args!("{v:016x}"))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        u64::from_str_radix(&String::deserialize(d)?, 16).map_err(serde::de::Error::custom)
    }
}
