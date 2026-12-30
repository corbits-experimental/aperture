//! Logical predicate contracts. Graph offsets never cross this boundary.
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scalar {
    Integer,
    Text,
    Boolean,
    Number,
}
impl Scalar {
    pub fn accepts(self, value: &Value) -> bool {
        match self {
            Self::Integer => value.is_i64(),
            Self::Text => value.is_string(),
            Self::Boolean => value.is_boolean(),
            Self::Number => value.is_number(),
        }
    }
}

mod fields;
pub use fields::FieldType;

/// An ordered key of entity references, optionally qualified by scalar fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PredicateSchema {
    pub name: String,
    pub version: u32,
    pub word: String,
    pub key: Vec<String>,
    /// Ordered role names. Required for keys longer than two.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub endpoints: Vec<String>,
    /// Required scalar fields distinguishing assertions with the same endpoints.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub identity: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub optional: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub structured: BTreeMap<String, FieldType>,
    #[serde(default)]
    pub value: Option<Scalar>,
    #[serde(default)]
    pub fields: BTreeMap<String, Scalar>,
    #[serde(default)]
    pub symmetric: bool,
    /// Additive fields with typed defaults can be absent from older rows.
    #[serde(default)]
    pub defaults: BTreeMap<String, Value>,
}
impl PredicateSchema {
    pub fn new(name: &str, word: &str, key: &[&str], value: Option<Scalar>) -> Self {
        Self {
            name: name.into(),
            word: word.into(),
            key: key.iter().map(|k| k.to_string()).collect(),
            version: 1,
            endpoints: Vec::new(),
            identity: Vec::new(),
            optional: BTreeSet::new(),
            structured: BTreeMap::new(),
            value,
            fields: BTreeMap::new(),
            symmetric: false,
            defaults: BTreeMap::new(),
        }
    }
    /// Role at a valid key position in a validated schema.
    pub fn endpoint(&self, i: usize) -> &str {
        if self.endpoints.is_empty() {
            ["source", "target"][i]
        } else {
            &self.endpoints[i]
        }
    }

    fn has_field(&self, name: &str) -> bool {
        self.fields.contains_key(name) || self.structured.contains_key(name)
    }

    fn accepts(&self, name: &str, v: &Value) -> bool {
        (v.is_null() && self.optional.contains(name))
            || self.fields.get(name).is_some_and(|t| t.accepts(v))
            || self.structured.get(name).is_some_and(|t| t.accepts(v))
    }

    pub fn validate(&self) -> Result<()> {
        let roles = if self.endpoints.is_empty() {
            self.key.len() <= 2
        } else {
            self.endpoints.len() == self.key.len()
                && distinct(&self.endpoints)
                && self
                    .endpoints
                    .iter()
                    .all(|k| valid(k) && !self.has_field(k))
        };
        if self.key.is_empty()
            || !self.key.iter().all(|k| valid_kind(k))
            || !roles
            || self
                .value
                .is_some_and(|v| self.key.len() != 1 || !self.identity.is_empty() || v == Scalar::Number)
            || (self.symmetric && !matches!(self.key.as_slice(), [a,b] if a == b))
            || self.version == 0
            || !self.name.split('.').all(valid)
            || !valid(&self.word)
            || !self.fields.keys().all(|k| valid(k))
            || self
                .structured
                .iter()
                .any(|(k, t)| !valid(k) || self.fields.contains_key(k) || !t.valid())
            || self
                .optional
                .iter()
                .any(|k| !self.has_field(k) || self.defaults.contains_key(k))
            || !distinct(&self.identity)
            || self
                .identity
                .iter()
                .any(|k| !self.fields.contains_key(k) || self.optional.contains(k))
            || self.defaults.iter().any(|(k, v)| !self.accepts(k, v))
        {
            return Err(Error::invalid(format!(
                "invalid predicate schema `{}`: check key, endpoints, identity, fields and defaults",
                self.name
            )));
        }
        Ok(())
    }

    /// Same-version readers must accept old rows without changing their meaning.
    /// A higher version starts a new ID namespace: producers must regenerate or
    /// explicitly migrate rows and references before validating against it.
    pub fn check_evolution(&self, old: &Self) -> Result<()> {
        old.validate()?;
        self.validate()?;
        if self.name != old.name || self.version < old.version {
            return Err(Error::invalid(
                "predicate evolution requires the same name and a nondecreasing version",
            ));
        }
        if self.version > old.version {
            return Ok(());
        }
        if self.word != old.word
            || self.key != old.key
            || (0..self.key.len()).any(|i| self.endpoint(i) != old.endpoint(i))
            || self.identity != old.identity
            || self.value != old.value
            || self.symmetric != old.symmetric
            || old
                .fields
                .iter()
                .any(|(k, t)| self.fields.get(k) != Some(t))
            || old
                .structured
                .iter()
                .any(|(k, t)| self.structured.get(k) != Some(t))
            || self.fields.keys().chain(self.structured.keys()).any(|k| {
                if old.has_field(k) {
                    self.optional.contains(k) != old.optional.contains(k)
                        || self.defaults.get(k) != old.defaults.get(k)
                } else {
                    !self.optional.contains(k) && !self.defaults.contains_key(k)
                }
            })
        {
            return Err(Error::invalid(format!(
                "{}: incompatible change; bump version and migrate or regenerate assertions",
                self.name
            )));
        }
        Ok(())
    }

    fn identity_values<'a>(&'a self, row: &'a Assertion) -> impl Iterator<Item = String> + 'a {
        self.identity.iter().map(|k| {
            let v = row
                .fields
                .get(k)
                .or_else(|| self.defaults.get(k))
                .unwrap_or(&Value::Null);
            // JSON float equality treats both signs of zero as equal.
            if v.is_f64() && v.as_f64() == Some(0.0) {
                "0.0".into()
            } else {
                v.to_string()
            }
        })
    }

    /// Stable across changes in evidence, certainty and non-key measurements.
    /// Validate rows before publishing references.
    pub fn assertion_id(&self, row: &Assertion) -> String {
        let mut key = row.key.clone();
        for (id, kind) in key.iter_mut().zip(&self.key) {
            if node_kind(kind)
                && let Some(node) = crate::NodeId::from_hex(id)
            {
                *id = node.to_string();
            }
        }
        if self.symmetric {
            key.sort();
        }
        let identity = self
            .identity
            .iter()
            .zip(self.identity_values(row))
            .collect::<Vec<_>>();
        let bytes = serde_json::to_vec(&(key, identity)).expect("string tuples serialize");
        format!(
            "{}@{}:{:016x}",
            self.name,
            self.version,
            crate::stable_hash(&bytes)
        )
    }
}

fn distinct(names: &[String]) -> bool {
    names.iter().collect::<BTreeSet<_>>().len() == names.len()
}

fn valid(w: &str) -> bool {
    w.starts_with(|c: char| c.is_ascii_lowercase())
        && w.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn node_kind(kind: &str) -> bool {
    matches!(kind, "function" | "symbol" | "type")
}

fn valid_kind(kind: &str) -> bool {
    node_kind(kind) || kind == "file" || kind.strip_prefix("entity:").is_some_and(valid)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CoverageStatus {
    /// Exhaustive over the declared key domains. Scope describes the meaning
    /// of membership, never a subset on which the producer happened to run.
    Complete,
    Partial,
    Unknown,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Assertion {
    pub key: Vec<String>,
    #[serde(default)]
    pub value: Value,
    #[serde(default)]
    pub fields: BTreeMap<String, Value>,
    pub certain: bool,
    #[serde(default)]
    pub evidence: BTreeSet<String>,
}
impl Assertion {
    pub fn new(key: Vec<String>, value: impl Into<Value>) -> Self {
        Self {
            key,
            value: value.into(),
            fields: BTreeMap::new(),
            certain: true,
            evidence: BTreeSet::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PredicateBatch {
    /// Runtime provenance only. Cannot be specified by a plugin or persisted.
    #[serde(skip)]
    pub reused: bool,
    pub coverage: CoverageStatus,
    pub scope: String,
    pub rows: Vec<Assertion>,
}
impl PredicateBatch {
    pub fn complete(scope: impl Into<String>, rows: Vec<Assertion>) -> Self {
        Self {
            reused: false,
            coverage: CoverageStatus::Complete,
            scope: scope.into(),
            rows,
        }
    }
    /// Reject incomplete inputs before inferring absence. Fold identical
    /// assertions, keeping every source of evidence and the strongest certainty.
    pub fn checked(mut self, schema: &PredicateSchema) -> Result<Self> {
        schema.validate()?;
        if self.coverage != CoverageStatus::Complete || self.scope.trim().is_empty() {
            return Err(Error::invalid(format!(
                "{}: incomplete or unspecified coverage ({})",
                schema.name, self.scope
            )));
        }
        for (i, row) in self.rows.iter_mut().enumerate() {
            for (name, v) in &schema.defaults {
                row.fields.entry(name.clone()).or_insert_with(|| v.clone());
            }
            for name in &schema.optional {
                row.fields.entry(name.clone()).or_insert(Value::Null);
            }
            if row.key.len() != schema.key.len()
                || row.key.iter().any(String::is_empty)
                || !schema
                    .value
                    .map_or_else(|| row.value.is_null(), |t| t.accepts(&row.value))
                || row.fields.len() != schema.fields.len() + schema.structured.len()
                || row.fields.iter().any(|(name, v)| !schema.accepts(name, v))
            {
                return Err(Error::invalid(format!(
                    "{} row {} does not match schema v{}",
                    schema.name,
                    i + 1,
                    schema.version
                )));
            }
            for (key, kind) in row.key.iter_mut().zip(&schema.key) {
                if node_kind(kind) {
                    *key = crate::NodeId::from_hex(key)
                        .ok_or_else(|| {
                            Error::invalid(format!(
                                "{} row {}: expected a {kind} id",
                                schema.name,
                                i + 1
                            ))
                        })?
                        .to_string();
                }
            }
            if schema.symmetric {
                row.key.sort();
            }
        }
        let compare = |a: &Assertion, b: &Assertion| {
            a.key
                .cmp(&b.key)
                .then_with(|| schema.identity_values(a).cmp(schema.identity_values(b)))
        };
        self.rows.sort_unstable_by(compare);
        let mut conflict = None;
        self.rows.dedup_by(|a, b| {
            if !compare(a, b).is_eq() {
                return false;
            }
            if a.value != b.value || a.fields != b.fields {
                conflict = Some(format!(
                    "{}: conflicting values for {:?}: {} {:?} and {} {:?}",
                    schema.name, a.key, a.value, a.fields, b.value, b.fields
                ));
            }
            b.evidence.append(&mut a.evidence);
            b.certain |= a.certain;
            true
        });
        if let Some(message) = conflict {
            return Err(Error::invalid(message));
        }
        Ok(self)
    }
}

#[cfg(test)]
mod contracts;
