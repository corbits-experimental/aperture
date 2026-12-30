use super::{Scalar, node_kind, valid, valid_kind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Closed records, ordered JSON arrays and single-entry objects for sums.
/// Reference checks cover syntax and type; target existence requires a registry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldType {
    Scalar(Scalar),
    Record(BTreeMap<String, FieldType>),
    Collection(Box<FieldType>),
    Sum(BTreeMap<String, FieldType>),
    /// Key kind, e.g. `function` or `entity:team`.
    EntityRef(String),
    /// Qualified predicate name. Values use `PredicateSchema::assertion_id`.
    AssertionRef(String),
}

impl FieldType {
    pub(super) fn valid(&self) -> bool {
        match self {
            Self::Scalar(_) => true,
            Self::Collection(t) => t.valid(),
            Self::Record(fields) | Self::Sum(fields) => {
                (!matches!(self, Self::Sum(_)) || !fields.is_empty())
                    && fields.iter().all(|(k, t)| valid(k) && t.valid())
            }
            Self::EntityRef(kind) => valid_kind(kind),
            Self::AssertionRef(name) => name.split('.').all(valid),
        }
    }

    pub fn accepts(&self, value: &Value) -> bool {
        match self {
            Self::Scalar(t) => t.accepts(value),
            Self::Collection(t) => value
                .as_array()
                .is_some_and(|a| a.iter().all(|v| t.accepts(v))),
            Self::Record(fields) | Self::Sum(fields) => value.as_object().is_some_and(|obj| {
                let count = if matches!(self, Self::Sum(_)) {
                    1
                } else {
                    fields.len()
                };
                obj.len() == count
                    && obj
                        .iter()
                        .all(|(k, v)| fields.get(k).is_some_and(|t| t.accepts(v)))
            }),
            Self::EntityRef(kind) => value.as_str().is_some_and(|id| {
                !id.is_empty() && (!node_kind(kind) || crate::NodeId::from_hex(id).is_some())
            }),
            Self::AssertionRef(name) => value
                .as_str()
                .and_then(|id| id.strip_prefix(name.as_str()))
                .and_then(|tail| tail.strip_prefix('@'))
                .and_then(|tail| tail.split_once(':'))
                .is_some_and(|(version, id)| {
                    version
                        .parse::<u32>()
                        .is_ok_and(|v| v > 0 && v.to_string() == version)
                        && crate::NodeId::from_hex(id).is_some_and(|v| v.to_string() == id)
                }),
        }
    }
}
