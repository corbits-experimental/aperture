//! One request format for every front end, and one owner per project index.

mod current;
mod dispatch;
mod owner;
mod precise;
mod trust;
pub use dispatch::{Service, to_report};
pub use owner::{Client, serve};
pub use trust::{is_trusted, trust};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Request { pub op: String, #[serde(default)] pub args: Map<String, Value> }

/// Every answer says what it was computed from and whether it is complete.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Reply {
    pub schema: u32,
    /// Increases whenever the index changes.
    pub snapshot: u64,
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<usize>,
    /// Pass back as `cursor` for the next page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    pub data: Value,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer { Ok(Reply), Error { kind: String, message: String } }
