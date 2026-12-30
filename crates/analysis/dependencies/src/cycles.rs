//! Circles of dependencies, and what to cut so that they end.

use crate::common;
use aperture_core::connection::connection;
use aperture_core::cuts;
use aperture_core::dependence::{Links, Which, arrows, chosen, links, shortest};
use aperture_core::layers::Layers;
use aperture_model::*;
use aperture_module_api::*;
use serde_json::{Value, json};
use std::collections::BTreeSet;

const STARTS: Limit = Limit::new("cycle_starts", 50, "Members of a dependency cycle from which its shortest loop is looked for.").within(1, 1_000_000);
const EXACT: Limit = Limit::new("exact_cut", 20, "Members up to which the smallest set of dependencies that ends a cycle is proven; each one more doubles time and memory.").within(2, 24);
const CUTS: Limit = Limit::new("cycle_cuts", 40, "Dependencies of the smallest set that ends a cycle that are listed.").within(1, 1_000_000);
pub const LIMITS: &[&Limit] = &[&STARTS, &EXACT, &CUTS];

pub struct Cycles;
impl Analysis for Cycles {
    fn manifest(&self) -> Manifest {
        let mut m = common(Manifest::new("cycles", "Which files or directories depend on each other in a circle, and (with view=cuts) which dependency to cut?").group("structure").words("circular,import loop,cut,break apart,feedback arc set,strongly connected"))
            .param("view", "findings, or cuts for what to cut in each cycle", "findings").param("limit", "cycles to show cuts for, the largest first", 3u64)
            .param("without", "as if these dependencies were gone: `a.rs -> b.rs`, several with commas between", "")
            .param("move", "as if a file or directory stood in another group, with `depth`: `core/event.rs -> api`", "").part_of("problems");
        m.params[0].default = 0u64.into();
        m
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        // On the whole project: a circle that also runs through other
        // directories is one of this directory too.
        let depth = cx.params.usize("depth");
        let (without, moved) = (arrows(cx.params.str("without"))?, arrows(cx.params.str("move"))?);
        if depth == 0 && !moved.is_empty() { return Err(Error::invalid("`move` puts a file into another group, so it needs `depth`, such as depth=2")); }
        let which = Which { without: &without, moved: &moved, ..chosen(&cx.params, "", depth) };
        let l = links(cx, which)?;
        let (ok, g) = (cx.scope()?, cx.graph()?);
        let mine: BTreeSet<String> = g.files().filter(|(_, n)| ok(n)).map(|(_, n)| which.group(n.path())).collect();
        let mine = |i: &u32| mine.contains(&l.nodes[*i as usize]);
        let adj = l.adjacency();
        let circles: Vec<Vec<u32>> = strongly_connected(&adj).into_iter().filter(|c| c.len() > 1 && c.iter().any(mine)).collect();
        let mut r = match cx.params.str("view") {
            "findings" => findings(cx, &l, &adj, &circles, &mine),
            "cuts" => what_to_cut(cx, &which, &l, &adj, circles)?,
            v => return Err(Error::invalid(format!("view `{v}`; use findings or cuts"))),
        };
        if !without.is_empty() || !moved.is_empty() { r.notes.push("As it would be after `without` and `move`; nothing was changed.".into()); }
        r.notes.extend(l.left_out());
        Ok(r)
    }
}
fn findings(cx: &AnalysisContext, l: &Links, adj: &Adjacency, circles: &[Vec<u32>], mine: &dyn Fn(&u32) -> bool) -> Report {
    let mut items = Vec::new();
    for c in circles {
        let set: BTreeSet<u32> = c.iter().copied().collect();
        // The shortest loop through one of them is the clearest example.
        let path = c.iter().filter(|i| mine(i)).take(cx.limit(&STARTS)).filter_map(|s| shortest(adj, &set, *s)).min_by_key(|p| p.len()).unwrap_or_default();
        let names: Vec<&str> = path.iter().chain(path.first()).map(|i| l.nodes[*i as usize].as_str()).collect();
        let at = path.first().zip(path.get(1)).and_then(|(a, b)| l.at.get(&(*a as usize, *b as usize))).cloned().unwrap_or_default();
        let id = format!("{:016x}", stable_hash(c.iter().map(|i| l.nodes[*i as usize].as_str()).collect::<Vec<_>>().join("\n").as_bytes()));
        let trail = path.iter().zip(path.iter().skip(1).chain(path.first())).filter_map(|(a, b)| Some(Step { at: l.at.get(&(*a as usize, *b as usize))?.clone(), says: format!("{} depends on {}", l.nodes[*a as usize], l.nodes[*b as usize]) })).collect();
        items.push(Finding { trail, ..Finding::new("dependency-cycle", Severity::Warning, at, format!("{} members depend on each other; shortest loop: {}", c.len(), names.join(" → ")), id) });
    }
    items.sort_by(|a, b| a.at.path.cmp(&b.at.path).then(a.message.cmp(&b.message)));
    let mut r = Report::new("Dependency cycles", Shape::Findings { items });
    if let Some(c) = circles.iter().max_by_key(|c| c.len()) {
        let depth = cx.params.usize("depth").to_string();
        let mut params = vec![("view", "cuts")];
        if depth != "0" { params.push(("depth", &depth)); }
        r = r.next("cycles", &params, &format!("shows what to cut; the largest cycle has {} members", c.len()));
    }
    r
}

/// For each circle the dependencies that hold it together, and the least that
/// would have to go.
fn what_to_cut(cx: &AnalysisContext, which: &Which, l: &Links, adj: &Adjacency, mut circles: Vec<Vec<u32>>) -> Result<Report> {
    circles.sort_by_key(|c| (std::cmp::Reverse(c.len()), c.iter().min().copied()));
    let (most, exact) = (cx.params.usize("limit"), cx.limit(&EXACT));
    let more = circles.len().saturating_sub(most);
    let layers = Layers::of(cx.config)?;
    let depth = which.depth;
    let sections = circles.iter().take(most).map(|c| {
        let mut c = c.clone();
        c.sort_unstable();
        let name = |i: u32| l.nodes[c[i as usize] as usize].as_str();
        let here: Adjacency = c.iter().map(|x| adj[*x as usize].iter().filter_map(|y| c.binary_search(y).ok().map(|k| k as u32)).collect()).collect();
        let link = |a: u32, b: u32| (c[a as usize] as usize, c[b as usize] as usize);
        let cost = |a: u32, b: u32| l.weight[&link(a, b)].0;
        let (least, proven) = cuts::smallest(&here, exact, &cost);
        let mut shown = cuts::single(&here);
        let known: BTreeSet<(u32, u32)> = shown.iter().map(|x| x.0).collect();
        let edges = here.iter().map(Vec::len).sum::<usize>();
        shown.extend(least.iter().filter(|e| !known.contains(e)).map(|e| (*e, c.len())));
        let forbidden = |a: u32, b: u32| depth == 0 && layers.forbids(name(a), name(b));
        // What breaks a rule should go anyway.
        for (a, v) in here.iter().enumerate() { for b in v { let e = (a as u32, *b); if forbidden(e.0, e.1) && !shown.iter().any(|x| x.0 == e) { shown.push((e, c.len())); } } }
        shown.sort_by_key(|((a, b), left)| (!forbidden(*a, *b), !least.contains(&(*a, *b)), *left, *a, *b));
        let kept = shown.len().min(12.max(least.len().min(cx.limit(&CUTS))));
        let hidden = shown.len() - kept;
        let rows = shown.into_iter().take(kept).map(|((a, b), left)| {
            let at = &l.at[&link(a, b)];
            let mut why = vec![];
            if forbidden(a, b) { why.push("breaks a [[layer]]"); }
            if least.contains(&(a, b)) { why.push("in the smallest set"); }
            if l.weight[&link(a, b)].1.iter().all(|w| &**w == "type-only") { why.push("types alone"); }
            Ok(vec![json!(name(a)), json!(name(b)), json!(at.line), json!(if left == 0 { "none".into() } else if left == c.len() { "the same".into() } else { format!("{left}") }), json!(carried(cx, name(a), name(b), which)?), json!(why.join(", "))])
        }).collect::<Result<Vec<Vec<Value>>>>()?;
        let mut r = Report::new(format!("Cycle of {}", c.len()), Shape::Table { columns: ["from", "to", "line", "cycle left", "names it carries", "note"].map(String::from).to_vec(), rows })
            .note(format!("{} of its {edges} dependencies end this cycle: {}.", least.len(), if proven { "proven to be the fewest" } else { "a small set, not proven smallest" }));
        r.omitted = hidden as u64;
        if edges > known.len() { r = r.note("What is not listed here leaves the cycle as large as it is when cut alone."); }
        Ok(r)
    }).collect::<Result<Vec<_>>>()?;
    let r = Report { omitted: more as u64, ..Report::new("What to cut", Shape::Sections { sections }) };
    Ok(if circles.is_empty() { r.note("There are no cycles.") } else { r })
}
/// The names that one file or directory uses of another, the most used first.
fn carried(cx: &AnalysisContext, a: &str, b: &str, which: &Which) -> Result<String> {
    let of = |x: &str| { let x = x.to_string(); move |p: &str| which.group(p) == x };
    let (g, c) = (cx.graph()?, connection(cx, &of(a), &of(b), cx.params.bool("tests"))?);
    let mut names = std::collections::BTreeMap::<&str, u32>::new();
    for u in c.uses.iter().filter(|u| u.sure) { *names.entry(g.at(u.name as usize).name()).or_default() += u.times; }
    let mut v: Vec<(&str, u32)> = names.into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    let n = v.len();
    let shown = v.into_iter().take(4).map(|x| x.0).collect::<Vec<_>>().join(", ");
    Ok(if n == 0 { "none, only the import".into() } else if n > 4 { format!("{shown} and {} more", n - 4) } else { shown })
}

/// Files in cycles, and in the largest of them.
fn tangled(cx: &AnalysisContext) -> Result<std::sync::Arc<(usize, usize)>> {
    cx.shared("files in cycles", || {
        let l = links(cx, Which { types: true, ..Default::default() })?;
        let v: Vec<usize> = strongly_connected(&l.adjacency()).into_iter().map(|c| c.len()).filter(|n| *n > 1).collect();
        Ok((v.iter().sum(), v.iter().copied().max().unwrap_or(0)))
    })
}
pub fn measures() -> Vec<std::sync::Arc<dyn ProjectMeasure>> {
    vec![
        measure(|_| MeasureInfo::count("cyclic-files", "files in dependency cycles", Better::Lower), |cx| Ok(Some(tangled(cx)?.0 as f64))),
        measure(|_| MeasureInfo::count("largest-cycle", "files in the largest cycle", Better::Lower), |cx| Ok(Some(tangled(cx)?.1 as f64))),
    ]
}
