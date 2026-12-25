//! Methods that can run in place of others: those of types that extend a
//! class or carry out an interface, said so in the code or, where nothing
//! does, by having all of its methods.

use aperture_model::*;
use aperture_query::vocabulary::{callable, is_type};
use rustc_hash::{FxHashMap, FxHashSet};

#[derive(Default)]
pub struct Kin { below: FxHashMap<u32, Vec<u32>>, above: FxHashMap<u32, Vec<u32>> }
impl Kin {
    /// What can run where this method is called.
    pub fn below(&self, method: u32) -> &[u32] { self.below.get(&method).map_or(&[], |v| v) }
    /// The methods in whose place this one can run.
    pub fn above(&self, method: u32) -> &[u32] { self.above.get(&method).map_or(&[], |v| v) }

    pub fn new(g: &CodeGraph) -> Kin {
        let folder = |i: usize| g.at(i).path().rsplit_once('/').map_or("", |p| p.0);
        let kind = |i: usize| SymbolKind::parse(g.at(i).sub());
        let own = |i: usize| g.out(i).filter(|(e, _)| e.kind == EdgeKind::Contains).filter_map(|(e, _)| g.idx(e.dst())).filter(|m| callable(&g.at(*m)) && kind(*m) != Some(SymbolKind::Constructor)).collect::<Vec<_>>();
        let types: Vec<usize> = g.symbols().filter(|(_, n)| is_type(n)).map(|(i, _)| i).collect();
        let mut has: FxHashMap<usize, Vec<usize>> = types.iter().map(|t| (*t, own(*t))).collect();
        // A method can be in another file than its type.
        let by_name: FxHashMap<(&str, &str), usize> = types.iter().map(|t| ((folder(*t), g.at(*t).name()), *t)).collect();
        for (m, n) in g.symbols().filter(|(m, _)| kind(*m) == Some(SymbolKind::Method)) {
            let Some((of, _)) = n.qname().rsplit_once('.') else { continue };
            if let Some(v) = by_name.get(&(folder(m), of)).and_then(|t| has.get_mut(t)) && !v.contains(&m) { v.push(m); }
        }
        // Each type with those right under it, and the methods that count.
        let mut under: FxHashMap<usize, Vec<(usize, Vec<usize>)>> = FxHashMap::default();
        for t in &types {
            for (e, _) in g.inc(*t).filter(|(e, _)| matches!(e.kind, EdgeKind::Extends | EdgeKind::Implements)) {
                let Some(k) = g.idx(e.src()).filter(|k| k != t) else { continue };
                // In `impl Trait for Type` they are in the block.
                let block = g.in_file(e.path()).find(|(_, n)| n.start <= e.start && e.end <= n.end && SymbolKind::parse(n.sub()) == Some(SymbolKind::Impl)).map(|n| n.0);
                under.entry(*t).or_default().push((k, block.map_or_else(|| has.get(&k).cloned().unwrap_or_default(), own)));
            }
        }
        let mut with: FxHashMap<(&str, &str), Vec<usize>> = FxHashMap::default();
        for t in types.iter().filter(|t| kind(**t) != Some(SymbolKind::Interface)) { for m in &has[t] { with.entry((g.at(*t).lang(), g.at(*m).name())).or_default().push(*t); } }
        for t in types.iter().filter(|t| kind(**t) == Some(SymbolKind::Interface)) {
            if under.contains_key(t) { continue; }
            let mut all = has[t].iter().map(|m| with.get(&(g.at(*t).lang(), g.at(*m).name())).map_or(&[][..], |v| v)).collect::<Vec<_>>();
            all.sort_by_key(|v| v.len());
            let Some((few, rest)) = all.split_first() else { continue };
            let fit: Vec<_> = few.iter().filter(|k| rest.iter().all(|v| v.contains(k))).map(|k| (*k, has[k].clone())).collect();
            if !fit.is_empty() { under.insert(*t, fit); }
        }
        let mut kin = Kin::default();
        for t in under.keys() {
            let (mut todo, mut seen) = (vec![*t], FxHashSet::from_iter([*t]));
            while let Some(k) = todo.pop() {
                for (low, methods) in under.get(&k).into_iter().flatten() {
                    for m in has.get(t).into_iter().flatten() { for o in methods.iter().filter(|o| *o != m && g.at(**o).name() == g.at(*m).name()) {
                        let v = kin.below.entry(*m as u32).or_default();
                        if !v.contains(&(*o as u32)) { v.push(*o as u32); kin.above.entry(*o as u32).or_default().push(*m as u32); }
                    } }
                    if seen.insert(*low) { todo.push(*low); }
                }
            }
        }
        for v in kin.below.values_mut().chain(kin.above.values_mut()) { v.sort_unstable(); }
        kin
    }
}
