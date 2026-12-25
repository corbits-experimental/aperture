//! Uses that could not be linked to anything, for example because they import
//! from build output that is not there. Dropping them would make it look
//! certain that nobody calls a function, so each may mean any of that name.

use super::*;
use crate::net::Draft;
use rayon::prelude::*;
use rustc_hash::FxHashSet;

/// A use from a thing of a name, which may be that of a member or of anything
/// else; `kind` is none if it was only imported by that name.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Use { from: u32, name: u32, member: bool, other: bool, kind: Option<u8> }
pub struct Lost { uses: Vec<Use>, /// Names, and the symbols that have them.
    named: Vec<(u32, u32)>, names: u32,
    /// What each file only names to export it again.
    offers: FxHashMap<u32, Vec<Span>> }

impl Lost {
    pub(super) fn new(s: &Setting) -> Lost {
        let g = &s.graph;
        let mut names: FxHashMap<(&str, &str), u32> = FxHashMap::default();
        let mut named: Vec<(u32, u32)> = g.symbols().map(|(i, n)| { let next = names.len() as u32; (*names.entry((n.lang(), n.name())).or_insert(next), i as u32) }).collect();
        let files: Vec<(u32, &str, &str)> = g.files().map(|(i, n)| (i as u32, n.path(), n.lang())).collect();
        let (view, around) = (s.cx.files, &s.around);
        type Told = (Vec<Use>, Option<(u32, Vec<Span>)>);
        let told: Vec<Told> = files.par_iter().with_max_len(16).filter_map(|(i, path, lang)| {
            let f = view.facts(path)?;
            let done: FxHashSet<u32> = g.written_in(path).filter(|e| e.best()).map(|e| e.start).collect();
            let star = f.imports.iter().any(|m| m.names.iter().any(|n| n.name == "*" && n.alias.is_empty()));
            let imported = |x: &str| f.imports.iter().any(|m| m.names.iter().any(|n| n.alias == x));
            // `b` in `a.b` is a member of something, unless `a` was imported
            // and may be a module; and in `Promise.b` of nothing here.
            let fits = |q: Option<&str>| -> (bool, bool) {
                let Some(q) = q else { return (false, true) };
                if q.contains("::") { return (true, true); }
                // `Cart` of `Cart.total`, `:Cart` or `Cart()[]`.
                let first = q.trim_start_matches([':', '\'']).split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$' | '?'))).next().unwrap_or(q);
                (matches!(first, "" | "?" | "this" | "self" | "super" | "cls") || star || imported(first) || names.contains_key(&(*lang, first)), q == "?" || star || imported(q))
            };
            let mut uses = vec![];
            let mut may = |name: &str, at: Span, fits: &dyn Fn() -> (bool, bool), kind| if !done.contains(&at.start) && let Some(name) = names.get(&(*lang, name)) {
                let (member, other) = fits();
                if member || other { uses.push(Use { from: around.of(path, at).unwrap_or(*i), name: *name, member, other, kind }); }
            };
            for r in &f.refs { may(f.name(r.name), r.span, &|| fits((r.qualifier != NONE).then(|| f.name(r.qualifier))), Some(r.kind as u8)); }
            // It may go by another name here.
            for (a, b, x) in &f.import_sites { if let Some(m) = f.imports.get(*a as usize) && let Some(n) = m.names.get(*b as usize) && n.alias != n.name { may(&n.name, *x, &|| (true, true), None); } }
            uses.sort_unstable();
            uses.dedup();
            let offers: Vec<Span> = f.imports.iter().filter(|m| m.exported).map(|m| m.span).collect();
            Some((uses, (!offers.is_empty()).then_some((*i, offers))))
        }).collect();
        let count = names.len() as u32;
        let mut used = vec![false; count as usize];
        let (mut uses, mut offers) = (Vec::with_capacity(told.iter().map(|t| t.0.len()).sum()), FxHashMap::default());
        for (u, o) in told { for u in &u { used[u.name as usize] = true; } uses.extend(u); offers.extend(o); }
        named.retain(|n| used[n.0 as usize]);
        Lost { uses, named, names: count, offers }
    }
    /// Is it named here only to export it again?
    pub fn passes_on(&self, file: u32, e: &Edge<'_>) -> bool { self.offers.get(&file).is_some_and(|v| v.iter().any(|m| m.start <= e.start && e.end <= m.end)) }
    /// The uses of these kinds, or of any if there are none, that may mean
    /// one of the picked symbols.
    pub fn links(&self, g: &CodeGraph, pick: fn(&Node<'_>) -> bool, kinds: &[RefKind]) -> Draft {
        let out = self.named.par_iter().filter_map(|(name, i)| { let n = g.at(*i as usize); pick(&n).then(|| (name * 2 + SymbolKind::parse(n.sub()).is_some_and(|k| k.is_member()) as u32, *i)) }).collect();
        let into = self.uses.iter().filter(|u| kinds.is_empty() || u.kind.is_none_or(|k| kinds.iter().any(|x| *x as u8 == k)))
            .flat_map(|u| [u.other.then_some((u.from, u.name * 2)), u.member.then_some((u.from, u.name * 2 + 1))]).flatten().collect();
        Draft { hubs: self.names * 2, into, out, ..Default::default() }
    }
}
