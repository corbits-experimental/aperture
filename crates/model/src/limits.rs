//! Limits: numbers that stop something from taking too long, too much memory
//! or too much room. Each stands beside the code it holds back, as a `const`
//! that also says what it is for, and a project sets it under `[limits]`.
//! There is no list to keep here: whoever puts modules together collects
//! what each of them declares.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limit {
    /// As in `[limits]`. It ends in the unit if that is not a count: `_mb`,
    /// `_kb`, `_bytes`, `_seconds`, `_ms`.
    pub name: &'static str,
    pub default: u64,
    pub least: u64,
    pub most: u64,
    /// What it counts, and what happens beyond.
    pub about: &'static str,
    /// What the index holds depends on it, so a new value makes a new index.
    pub indexed: bool,
}
impl Limit {
    pub const fn new(name: &'static str, default: u64, about: &'static str) -> Limit { Limit { name, default, least: 0, most: u32::MAX as u64, about, indexed: false } }
    /// The values that work. Beyond `most` something else would break first.
    pub const fn within(self, least: u64, most: u64) -> Limit { assert!(least <= self.default && self.default <= most); Limit { least, most, ..self } }
    pub const fn indexed(self) -> Limit { Limit { indexed: true, ..self } }
}

/// The one number for memory. Whoever needs much of it takes a share, fixed
/// where it is used; what is written at the same time adds up to less than all.
pub const MEMORY: Limit = Limit::new("memory_mb", 1_000, "Memory to work with. With less, more is read again or written to disk in smaller parts, which takes longer.").within(50, 10_000_000);

/// What a project chose; everything else is as declared.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Limits(Arc<BTreeMap<String, u64>>);
impl Limits {
    pub fn new(chosen: impl IntoIterator<Item = (String, u64)>) -> Limits { Limits(Arc::new(chosen.into_iter().collect())) }
    /// Not for inner loops: ask once, before.
    pub fn of(&self, l: &Limit) -> u64 { self.0.get(l.name).map_or(l.default, |v| *v.clamp(&l.least, &l.most)) }
    pub fn size(&self, l: &Limit) -> usize { self.of(l) as usize }
    /// Bytes that someone may use who is given this part of [`MEMORY`].
    pub fn share(&self, percent: u64) -> usize { (self.of(&MEMORY) * 10_000 * percent) as usize }
    /// What is wrong with the choice, given all there is to choose.
    pub fn check(&self, all: &[&Limit]) -> Result<(), String> {
        for (name, v) in self.0.iter() {
            let Some(l) = all.iter().find(|l| l.name == name) else {
                let near = all.iter().map(|l| (distance(l.name, name), l.name)).min().filter(|x| x.0 <= 2 + name.len() / 4);
                return Err(format!("[limits] {name}: there is no such limit; {}`aperture limits` lists them", near.map_or(String::new(), |x| format!("did you mean `{}`? ", x.1))));
            };
            if !(l.least..=l.most).contains(v) { return Err(format!("[limits] {name} = {v}: this must be from {} to {}", l.least, l.most)); }
        }
        Ok(())
    }
}
/// How many letters to change to make one of the other.
fn distance(a: &str, b: &str) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.bytes().enumerate() {
        let mut before = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.bytes().enumerate() { let up = row[j + 1]; row[j + 1] = (before + (x != y) as usize).min(up + 1).min(row[j] + 1); before = up; }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    const ROWS: Limit = Limit::new("some_rows", 10, "Rows.").within(1, 20);
    #[test]
    fn chosen_or_as_declared_and_mistakes_are_explained() {
        let l = |n: &str, v| Limits::new([(n.to_string(), v)]);
        assert_eq!((Limits::default().of(&ROWS), l("some_rows", 15).of(&ROWS)), (10, 15));
        assert_eq!(l("some_rows", 15).check(&[&ROWS]), Ok(()));
        assert_eq!(l("some_row", 15).check(&[&ROWS]).unwrap_err(), "[limits] some_row: there is no such limit; did you mean `some_rows`? `aperture limits` lists them");
        assert!(!l("else", 15).check(&[&ROWS]).unwrap_err().contains("did you mean"));
        assert_eq!(l("some_rows", 21).check(&[&ROWS]).unwrap_err(), "[limits] some_rows = 21: this must be from 1 to 20");
    }
}
