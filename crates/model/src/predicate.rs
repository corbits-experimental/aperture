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

/// The ordered key identifies an assertion. A unary key has a scalar value;
/// binary keys can carry named measurements alongside the link.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PredicateSchema {
    pub name: String,
    pub version: u32,
    pub word: String,
    pub key: Vec<String>,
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
            value,
            fields: BTreeMap::new(),
            symmetric: false,
            defaults: BTreeMap::new(),
        }
    }
    pub fn validate(&self) -> Result<()> {
        let valid = |w: &str| {
            w.starts_with(|c: char| c.is_ascii_lowercase())
                && w.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        };
        let shape = match self.key.as_slice() {
            [_] => self.value.is_some_and(|v| v != Scalar::Number) && !self.symmetric,
            [a, b] => self.value.is_none() && (!self.symmetric || a == b),
            _ => false,
        };
        if self
            .defaults
            .iter()
            .any(|(k, v)| !self.fields.get(k).is_some_and(|t| t.accepts(v)))
            || !shape
            || self.version == 0
            || !self.name.split('.').all(valid)
            || !valid(&self.word)
            || self.fields.keys().any(|k| !valid(k))
            || self.key.iter().any(|k| {
                !matches!(&**k, "file" | "function" | "type" | "symbol")
                    && !k.strip_prefix("entity:").is_some_and(valid)
            })
        {
            return Err(Error::invalid(format!(
                "invalid predicate schema `{}`: expected a typed property or a binary relation",
                self.name
            )));
        }
        Ok(())
    }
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
            if row.key.len() != schema.key.len()
                || row.key.iter().any(String::is_empty)
                || !schema
                    .value
                    .map_or_else(|| row.value.is_null(), |t| t.accepts(&row.value))
                || row.fields.len() != schema.fields.len()
                || schema
                    .fields
                    .iter()
                    .any(|(name, t)| !row.fields.get(name).is_some_and(|v| t.accepts(v)))
            {
                return Err(Error::invalid(format!(
                    "{} row {} does not match schema v{}",
                    schema.name,
                    i + 1,
                    schema.version
                )));
            }
            for (key, kind) in row.key.iter_mut().zip(&schema.key) {
                if matches!(kind.as_str(), "function" | "symbol" | "type") {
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
        self.rows.sort_unstable_by(|a, b| a.key.cmp(&b.key));
        let mut conflict = None;
        self.rows.dedup_by(|a, b| {
            if a.key != b.key {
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
mod tests {
    use super::*;
    #[test]
    fn duplicate_keys_merge_evidence_and_distinct_values_conflict() {
        let mut p = PredicateSchema::new("example.pairs", "pairs", &["file", "file"], None);
        p.symmetric = true;
        p.fields.insert("n".into(), Scalar::Integer);
        p.defaults.insert("n".into(), 0.into());
        let mut a = Assertion::new(vec!["a".into(), "b".into()], ());
        a.certain = false;
        a.evidence.insert("source a".into());
        let mut b = a.clone();
        b.evidence = ["source b".into()].into();
        b.certain = true;
        b.key.reverse();
        b.fields.insert("n".into(), 0.into());
        let batch = PredicateBatch::complete("all", vec![a.clone(), b.clone()])
            .checked(&p)
            .unwrap();
        assert_eq!(batch.rows.len(), 1);
        assert!(batch.rows[0].certain);
        assert_eq!(batch.rows[0].evidence.len(), 2);
        b.fields.insert("n".into(), 1.into());
        for rows in [vec![a.clone(), b.clone()], vec![b, a]] {
            assert!(PredicateBatch::complete("all", rows).checked(&p).is_err());
        }
        p.defaults.insert("n".into(), "invalid".into());
        assert!(p.validate().is_err());
    }
    #[test]
    fn coverage_and_type_are_mandatory() {
        let p = PredicateSchema::new("example.score", "score", &["file"], Some(Scalar::Integer));
        for coverage in [CoverageStatus::Partial, CoverageStatus::Unknown] {
            let mut b = PredicateBatch::complete("all", vec![]);
            b.coverage = coverage;
            assert!(b.checked(&p).is_err());
        }
        let b = PredicateBatch::complete("all", vec![Assertion::new(vec!["a".into()], true)]);
        assert!(b.checked(&p).is_err());
        assert!(serde_json::from_str::<PredicateBatch>(r#"{"scope":"all","rows":[]}"#).is_err());
    }
}
