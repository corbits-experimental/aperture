//! What nothing uses, and what only tests use.

use crate::Abilities;
use aperture_model::*;
use aperture_module_api::*;
use std::collections::BTreeMap;

/// Who uses a symbol, apart from itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Users { Nobody, Tests, Code }

/// Could it be told that nothing uses this symbol? Not of members, which may
/// satisfy an interface, nor of what is run by its name.
pub fn told(cx: &AnalysisContext, n: &Node<'_>) -> bool {
    let k = SymbolKind::parse(n.sub()).unwrap_or(SymbolKind::Other);
    if n.attrs().contains("\"framework\"") || k.is_member() || matches!(k, SymbolKind::Impl | SymbolKind::Module | SymbolKind::Other) || matches!(n.name(), "main" | "init" | "_" | "default") || n.name().starts_with("__") && n.name().ends_with("__") || cx.tests.symbol(n) && ["test", "Test", "Benchmark"].iter().any(|t| n.name().starts_with(t)) { return false; }
    let rules = cx.files.semantics(n.lang());
    if k.is_callable() && cx.tests.file(n.path()) && rules.test_names.iter().any(|t| n.name().starts_with(t)) { return false; }
    !n.path().split('/').any(|d| rules.data_dirs.contains(&d))
}
/// Is it for callers that the index does not see? One without a body is
/// written in assembly, which others link to as well.
fn called_from_outside(cx: &AnalysisContext, n: &Node<'_>) -> bool {
    let rules = cx.files.semantics(n.lang());
    SymbolKind::parse(n.sub()).is_some_and(|k| k.is_callable()) && !rules.called_from_outside.is_empty() && cx.files.source(n.path()).is_some_and(|s| s.get(n.start as usize..n.end as usize).is_some_and(|t| !t.contains('{')) || s.lines().any(|l| rules.called_from_outside.iter().any(|w| l.strip_prefix(w).is_some_and(|r| r.split_whitespace().next() == Some(n.name())))))
}
pub fn users(cx: &AnalysisContext, g: &CodeGraph, i: usize) -> Users { used(cx, g, i, true) }
/// Does it only import a name, or pass it on? Then it may be offered to others,
/// but is not used yet. A style that is composed is, and what its own file
/// exports by default may be loaded by the name of the file.
fn brings(g: &CodeGraph, e: &Edge<'_>, from: usize, to: &Node<'_>) -> bool { e.detail() == "import" && g.at(from).kind == NodeKind::File && e.path() != to.path() }
fn used(cx: &AnalysisContext, g: &CodeGraph, i: usize, brought: bool) -> Users {
    let n = g.at(i);
    // What an `impl` says, such as `type Item`, is for its trait.
    if g.inc(i).any(|(e, j)| e.kind == EdgeKind::Contains && g.at(j).sub() == "impl") { return Users::Code; }
    let own = cx.tests.symbol(&n);
    g.inc(i).filter(|(e, j)| {
        let by = g.at(*j);
        e.kind.is_use() && (brought || !brings(g, e, *j, &n)) && !(by.sub() == "impl" && by.name() == n.name()) && !(by.path() == n.path() && n.start <= by.start && by.end <= n.end && by.kind == NodeKind::Symbol)
    }).map(|(e, j)| if !own && (cx.tests.file(e.path()) || cx.tests.symbol(&g.at(j))) { Users::Tests } else { Users::Code }).max().unwrap_or(if called_from_outside(cx, &n) { Users::Code } else { Users::Nobody })
}

/// A symbol of one version of the project, with who uses it there.
#[derive(Clone, Debug)]
pub struct Known {
    pub path: String, pub name: String, pub kind: String, pub at: Location, pub users: Users,
    /// May other projects use it? `None` if nobody can tell. What is never
    /// published is used in this project or not at all.
    pub offered: Option<bool>,
    /// Something of its name is used and could not be linked.
    pub doubted: bool,
    /// Where in the list those are that use it, if all who do are in it. What
    /// only leftovers use is left over as well.
    pub within: Option<Vec<u32>>,
}
/// Those that only `gone` and each other's followers use, each with the first
/// of `gone` that it follows.
pub fn followers(all: &[Known], gone: &[usize]) -> Vec<(usize, usize)> {
    let mut of: BTreeMap<usize, usize> = gone.iter().map(|i| (*i, *i)).collect();
    let mut uses: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, k) in all.iter().enumerate() { for u in k.within.iter().flatten() { uses.entry(*u as usize).or_default().push(i); } }
    let (mut todo, mut out) = (gone.to_vec(), vec![]);
    while let Some(i) = todo.pop() {
        for f in uses.get(&i).into_iter().flatten() {
            let k = &all[*f];
            if of.contains_key(f) || k.doubted || k.offered == Some(true) || !k.within.iter().flatten().all(|u| of.contains_key(&(*u as usize)) || *u as usize == *f) { continue; }
            let root = of[&i];
            of.insert(*f, root);
            out.push((*f, root));
            todo.push(*f);
        }
    }
    out
}
/// All of which that can be told.
pub fn known(cx: &AnalysisContext) -> Result<Vec<Known>> {
    let (g, s) = (cx.graph()?, cx.surface()?);
    let doubted = cx.unlinked()?.doubted(&g);
    let listed: Vec<usize> = g.symbols().filter(|(_, n)| told(cx, n)).map(|(i, _)| i).collect();
    let at: BTreeMap<usize, u32> = listed.iter().enumerate().map(|(k, i)| (*i, k as u32)).collect();
    // The use is of what it stands in: a method's is its type's.
    let place = |mut j: usize| loop {
        if let Some(k) = at.get(&j) { return Some(*k); }
        j = g.inc(j).find(|(e, _)| e.kind == EdgeKind::Contains).map(|(_, j)| j)?;
    };
    let within = |i: usize| -> Option<Vec<u32>> {
        let mut v = g.inc(i).filter(|(e, j)| e.kind.is_use() && !brings(&g, e, *j, &g.at(i))).map(|(_, j)| place(j)).collect::<Option<Vec<u32>>>()?;
        v.sort_unstable();
        v.dedup();
        (!v.is_empty()).then_some(v)
    };
    Ok(listed.iter().map(|i| (*i, g.at(*i))).map(|(i, n)| {
        let private = s.package_of(n.path(), n.lang()).is_some_and(|p| p.private);
        let offered = if private || !n.exported { Some(false) } else { s.is_public(&g, cx.files, i) };
        Known { path: n.path().into(), name: n.qname().into(), kind: n.sub().into(), at: location(&n), users: used(cx, &g, i, offered == Some(true)), offered, doubted: doubted.contains(&(i as u32)), within: within(i) }
    }).collect())
}
