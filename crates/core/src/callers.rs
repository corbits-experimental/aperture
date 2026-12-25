//! Every place that calls a function, or why nobody can list them. Whoever
//! wants to change what a function takes or gives has to know this first.

use crate::Abilities;
use crate::around::{callable, is_type};
use crate::surface::Surface;
use aperture_model::*;
use aperture_module_api::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::Arc;

/// A call: the thing that makes it, and where the name of what is called starts.
#[derive(Clone, Debug, PartialEq)]
pub struct Site { pub from: usize, pub path: String, pub at: u32 }
/// Why there may be more callers than the project shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Why {
    /// Its package offers it to others.
    Public,
    /// No package says whether it does.
    MaybePublic,
    /// It is handed on as a value, so that whoever gets it may call it.
    Value,
    /// A call of an interface or of a type it inherits from may run it, or the
    /// other way round.
    Dispatch,
    /// A framework or the language itself runs it by name.
    ByName,
    /// A use that leads nowhere, or was linked by a guess, may mean it.
    Unlinked,
    /// A call of it means another definition just as well, as where there is
    /// one for each platform.
    Shared,
}
impl Why {
    /// Completes "not judged, as they …".
    pub fn says(self) -> &'static str {
        match self {
            Why::Public => "are public in their package",
            Why::MaybePublic => "are exported, and no package says whether to other projects",
            Why::Value => "are handed on as values",
            Why::Dispatch => "take part in dynamic dispatch",
            Why::ByName => "are run by a framework or the language",
            Why::Shared => "share their calls with another definition, such as one for each platform",
            Why::Unlinked => "may be meant by a use that could not be linked for sure",
        }
    }
}
pub struct Callers { graph: Arc<CodeGraph>, dispatch: Arc<Dispatch>, surface: Arc<Surface>, open: FxHashSet<u32>, doubted: FxHashSet<u32>,
    /// The type that makes objects with each constructor.
    makes: FxHashMap<u32, u32> }
impl Callers {
    pub(crate) fn new(cx: &AnalysisContext) -> Result<Callers> {
        let (graph, around, unlinked) = (cx.graph()?, cx.around()?, cx.unlinked()?);
        let makes = graph.nodes().filter(|(_, n)| callable(n) && n.sub() == SymbolKind::Constructor.as_str())
            .filter_map(|(i, _)| Some((i as u32, graph.inc(i).find(|(e, j)| e.kind == EdgeKind::Contains && is_type(&graph.at(*j)))?.1 as u32))).collect();
        Ok(Callers {
            open: unlinked.open(&graph, cx.files, &around).into_iter().map(|x| x.1).collect(), doubted: unlinked.doubted(&graph),
            makes, dispatch: cx.dispatch()?, surface: cx.surface()?, graph,
        })
    }
    /// All calls of a function, or why there may be others. With `public` those
    /// from other projects do not count as a reason.
    pub fn of(&self, files: &dyn FactsView, function: usize, public: bool) -> std::result::Result<Vec<Site>, Why> {
        let (g, i) = (&*self.graph, function as u32);
        // To make an object of a type is to call its constructor, and that of
        // a type that extends it may run it too.
        let class = self.makes.get(&i).copied();
        let named = class.unwrap_or(i);
        if self.open.contains(&i) { return Err(Why::ByName); }
        if self.dispatch.above(function).len() + self.dispatch.below(function).len() > 0 { return Err(Why::Dispatch); }
        if class.is_some_and(|c| g.inc(c as usize).any(|(e, _)| matches!(e.kind, EdgeKind::Extends | EdgeKind::Implements))) { return Err(Why::Dispatch); }
        if self.dispatch.holder(function).is_some() { return Err(Why::Value); }
        // The graph has no lasting order, so of several reasons the first in
        // the list of them is given, not the first that is met.
        let (mut sites, mut open): (Vec<Site>, Option<Why>) = (vec![], None);
        let mut because = |w: Why| open = Some(open.map_or(w, |o| o.min(w)));
        for (e, from) in g.inc(function).chain(class.into_iter().flat_map(|c| g.inc(c as usize))) {
            if !e.kind.is_use() || e.detail() == "import" { continue; }
            if e.kind != EdgeKind::Calls { if e.kind == EdgeKind::References { because(Why::Value); } continue; }
            if e.confidence() <= Confidence::Heuristic { because(Why::Unlinked); continue; }
            if g.out(from).any(|(o, to)| o.start == e.start && o.kind == EdgeKind::Calls && o.path() == e.path() && to != function && class != Some(to as u32)) { because(Why::Shared); }
            sites.push(Site { from, path: e.path().to_string(), at: e.start });
        }
        if let Some(w) = open { return Err(w); }
        if self.doubted.contains(&named) { return Err(Why::Unlinked); }
        if !public { match self.surface.is_public(g, files, named as usize) { Some(true) => return Err(Why::Public), None => return Err(Why::MaybePublic), Some(false) => {} } }
        sites.sort_by(|a, b| (&a.path, a.at).cmp(&(&b.path, b.at)));
        sites.dedup_by(|a, b| a.path == b.path && a.at == b.at);
        Ok(sites)
    }
}
