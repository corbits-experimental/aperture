//! What encloses what.

use aperture_model::*;
use rustc_hash::FxHashMap;

pub fn callable(n: &Node<'_>) -> bool { n.kind == NodeKind::Symbol && SymbolKind::parse(&n.sub()).is_some_and(|k| k.is_callable()) }
pub fn is_type(n: &Node<'_>) -> bool { n.kind == NodeKind::Symbol && SymbolKind::parse(&n.sub()).is_some_and(|k| k.is_type()) }

/// What has code in it: functions and types, and the rules of a style sheet.
fn encloses(n: &Node<'_>) -> bool { callable(n) || is_type(n) || n.kind == NodeKind::Symbol && matches!(SymbolKind::parse(n.sub()), Some(SymbolKind::Selector | SymbolKind::Keyframes)) }

/// The functions and types of each file, and what encloses a place.
pub struct Around { of: FxHashMap<String, (u32, Vec<(u32, u32, u32, bool)>)> }
impl Around {
    pub fn new(g: &CodeGraph) -> Self {
        let mut of: FxHashMap<String, (u32, Vec<(u32, u32, u32, bool)>)> = FxHashMap::default();
        for (i, n) in g.files() { of.insert(n.path().to_string(), (i as u32, vec![])); }
        for (i, n) in g.nodes() { if encloses(&n) && let Some(f) = of.get_mut(n.path()) { f.1.push((n.start, n.end, i as u32, callable(&n))); } }
        Around { of }
    }
    pub fn file(&self, path: &str) -> Option<u32> { Some(self.of.get(path)?.0) }
    /// The function that encloses it most closely, or else the file.
    pub fn of(&self, path: &str, s: Span) -> Option<u32> { let (f, v) = self.of.get(path)?; Some(v.iter().filter(|f| f.3 && f.0 <= s.start && s.end <= f.1).min_by_key(|f| f.1 - f.0).map_or(*f, |f| f.2)) }
    /// Every function and type around it, or with `under` every one in it.
    pub fn all(&self, path: &str, s: Span, under: bool) -> Vec<u32> { self.of.get(path).into_iter().flat_map(|x| &x.1).filter(|f| (if under { s.start <= f.0 && f.1 <= s.end } else { f.0 <= s.start && s.end <= f.1 }) && f.1 - f.0 != s.end - s.start).map(|f| f.2).collect() }
}
