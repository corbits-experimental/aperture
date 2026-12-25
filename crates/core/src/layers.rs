//! The layers that a project declares, and which may use which.

use aperture_model::*;
use aperture_module_api::toml_value::{Config, Layer};
use std::collections::BTreeSet;

pub struct Layers<'a> { pub all: &'a [Layer], globs: Vec<globset::GlobSet> }
impl<'a> Layers<'a> {
    pub fn of(c: &'a Config) -> Result<Self> {
        let known: BTreeSet<&str> = c.layers.iter().map(|l| l.name.as_str()).collect();
        if known.len() != c.layers.len() { return Err(Error::invalid("two layers share a name")); }
        let globs = c.layers.iter().map(|l| {
            if let Some(x) = l.may_use.iter().find(|u| *u != "*" && !known.contains(u.as_str())) { return Err(Error::invalid(format!("layer `{}` may use `{x}`, which is not a layer", l.name))); }
            let mut b = globset::GlobSetBuilder::new();
            for p in &l.paths { b.add(globset::Glob::new(p).map_err(|e| Error::invalid(e.to_string()))?); }
            b.build().map_err(|e| Error::invalid(e.to_string()))
        }).collect::<Result<_>>()?;
        Ok(Layers { all: &c.layers, globs })
    }
    /// The first that matches wins, so specific layers go first.
    pub fn at(&self, path: &str) -> Option<usize> { self.globs.iter().position(|g| g.is_match(path)) }
    pub fn allows(&self, from: usize, to: usize) -> bool { from == to || self.all[from].may_use.iter().any(|u| *u == self.all[to].name || u == "*") }
    /// Is this file kept from using that one?
    pub fn forbids(&self, from: &str, to: &str) -> bool { self.at(from).zip(self.at(to)).is_some_and(|(a, b)| !self.allows(a, b)) }
}
