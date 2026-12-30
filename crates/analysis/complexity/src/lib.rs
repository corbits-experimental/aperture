//! Cyclomatic and cognitive complexity, nesting, parameters and length.

use aperture_core::folded::Folded;
use aperture_model::*;
use aperture_module_api::tree_sitter::{Node, Tree};
use aperture_module_api::*;
use rayon::prelude::*;

/// Computes the metrics while the syntax tree exists.
pub struct ComplexityMetrics;
impl SyntaxAnalysis for ComplexityMetrics {
    fn id(&self) -> &'static str { "complexity" }
    fn version(&self) -> u32 { 3 }
    fn visit(&self, src: &str, tree: &Tree, v: &Vocabulary, limits: &Limits, f: &mut FileFacts) {
        let nesting = limits.of(&NESTING) as u32;
        #[derive(Clone, Copy, Default)] struct M { cyclomatic: u32, cognitive: u32, depth: u32 }
        let mut m = vec![M::default(); f.defs.len()];
        // Callables by start; nested closures count towards the one around them.
        // So does `const state = make(() => { … })`, if it stands in no callable.
        let mut order: Vec<u32> = (0..f.defs.len() as u32).filter(|i| { let k = f.defs[*i as usize].kind; k.is_callable() || matches!(k, SymbolKind::Constant | SymbolKind::Variable | SymbolKind::Property) }).collect();
        order.sort_by_key(|i| (f.defs[*i as usize].span.start, std::cmp::Reverse(f.defs[*i as usize].span.end)));
        let (mut next, mut open): (usize, Vec<(u32, u32, u32)>) = (0, vec![]); // def, end, base nesting
        let mut begun = vec![false; f.defs.len()]; // its own node was passed
        let mut nest: Vec<u32> = Vec::new(); // end bytes of open nesting nodes
        let mut c = tree.walk();
        let mut level = 0u32;
        // Ancestors by depth: asking the tree for a parent is a search.
        let mut path: Vec<Node> = Vec::new();
        loop {
            let n = c.node();
            path.truncate(level as usize);
            path.push(n);
            let parent = path.len().checked_sub(2).map(|i| path[i]);
            let at = n.start_byte() as u32;
            while nest.last().is_some_and(|e| *e <= at) { nest.pop(); }
            while open.last().is_some_and(|o| o.1 <= at) { open.pop(); }
            while next < order.len() && f.defs[order[next] as usize].span.start <= at {
                let i = order[next];
                open.push((i, f.defs[i as usize].span.end, nest.len() as u32));
                next += 1;
            }
            if n.is_named() && let Some(&(i, _, base)) = open.last() {
                let k = n.kind();
                let depth = (nest.len() as u32).saturating_sub(base);
                let x = &mut m[i as usize];
                if v.branches.contains(&k) && !is_default(n, src) { x.cyclomatic += 1; }
                // The first function in a definition is what it defines, and not
                // nesting inside itself.
                let own = v.functions.contains(&k) && depth == 0 && !begun[i as usize];
                begun[i as usize] |= own;
                if v.nesting.contains(&k) && !own {
                    // `else if` continues a chain instead of nesting deeper.
                    let chain = parent.is_some_and(|p| p.kind() == "else_clause" || p.kind() == k && p.child_by_field_name("alternative") == Some(n));
                    let function = v.functions.contains(&k);
                    if !function { x.cognitive += if chain { 1 } else { 1 + depth }; }
                    if !chain { nest.push(n.end_byte() as u32); }
                    x.depth = x.depth.max(depth + !chain as u32);
                }
                // Another way to go costs one, however deep it stands. Where it
                // is an `if` of its own, that one was counted as the chain.
                let another = match k {
                    "elif_clause" => true,
                    "else_clause" => !n.named_child(0).is_some_and(|c| matches!(c.kind(), "if_statement" | "if_expression")),
                    "block" => parent.is_some_and(|p| p.kind() == "if_statement" && p.child_by_field_name("alternative") == Some(n)),
                    _ => false,
                };
                if another { x.cognitive += 1; }
                if v.binary.contains(&k) && let Some(op) = operator(n, v, src) {
                    x.cyclomatic += 1;
                    // A run of the same operator reads as one condition.
                    if parent.filter(|p| v.binary.contains(&p.kind())).and_then(|p| operator(p, v, src)) != Some(op) { x.cognitive += 1; }
                }
            }
            if level < nesting && c.goto_first_child() { level += 1; continue; }
            loop {
                if c.goto_next_sibling() { break; }
                if !c.goto_parent() { finish(f, tree, v, &m.iter().map(|m| (m.cyclomatic, m.cognitive, m.depth)).collect::<Vec<_>>(), &begun); return; }
                level -= 1;
            }
        }
    }
}
fn operator(n: Node, v: &Vocabulary, src: &str) -> Option<usize> {
    let mut c = n.walk();
    
    n.children(&mut c).find_map(|x| v.short_circuit.iter().position(|s| *s == x.kind() || !x.is_named() && src.get(x.byte_range()) == Some(*s)))
}
/// `_ =>` and `default:` are the fall-through path, not a decision.
fn is_default(n: Node, src: &str) -> bool {
    n.kind() == "match_arm" && n.child_by_field_name("pattern").and_then(|p| src.get(p.byte_range())) == Some("_")
        || n.kind() == "case_clause" && src.get(n.byte_range()).is_some_and(|t| t.starts_with("case _"))
}
fn finish(f: &mut FileFacts, tree: &Tree, v: &Vocabulary, m: &[(u32, u32, u32)], begun: &[bool]) {
    let starts = f.line_starts.clone();
    for ((d, (cy, co, depth)), ran) in f.defs.iter_mut().zip(m).zip(begun) {
        let lines = line_of(&starts, d.span.end.max(1) - 1) - line_of(&starts, d.span.start) + 1;
        d.metrics.push(("lines".into(), lines as f64));
        // A value counts if a function is given to what makes it.
        if !d.kind.is_callable() && !(*ran && *cy > 0) { continue; }
        let params = tree.root_node().descendant_for_byte_range(d.name_span.start as usize, d.name_span.end as usize).and_then(|n| {
            let mut n = Some(n);
            for _ in 0..4 { let x = n?; if let Some(p) = x.child_by_field_name("parameters").or_else(|| x.child_by_field_name("value").and_then(|v| v.child_by_field_name("parameters"))) { return Some(p); } n = x.parent(); }
            None
        }).map_or(0, |p| { let mut c = p.walk(); p.named_children(&mut c).filter(|x| v.parameters.contains(&x.kind())).count() });
        d.metrics.extend([("complexity".into(), *cy as f64 + 1.0), ("cognitive".into(), *co as f64), ("nesting".into(), *depth as f64), ("parameters".into(), params as f64)]);
    }
}

/// Not stored with a function, as it follows from who calls it.
const FOLDED: &str = "folded";
/// Ranks, buckets or maps the metrics.
pub struct Complexity;
impl Analysis for Complexity {
    fn manifest(&self) -> Manifest {
        let mut m = Manifest::new("complexity", "Which functions are hardest to test and follow, and how is complexity spread?").group("quality").words("cognitive,cyclomatic,hard to read,refactor,long function")
            .param("metric", "complexity, cognitive, folded, nesting, parameters or lines", "complexity")
            .param("view", "ranking, histogram or treemap", "ranking")
            .param("path", "directory or glob", "").param("limit", "rows", 30u64);
        m.details = "`folded` is the cognitive complexity a function would have if every function with a single caller were inlined into that caller, in whichever file it stands. Extracting such functions lowers `cognitive`, but not `folded`.".into();
        m
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let name = cx.params.str("metric");
        if name != FOLDED && !MEASURED.contains(&name) { return Err(Error::invalid(format!("metric `{name}`; use one of {}, {FOLDED}", MEASURED.join(", ")))); }
        let ok = cx.scope()?;
        let g = cx.graph()?;
        let folded = if name == FOLDED { Some(Folded::project(cx)?) } else { None };
        let functions = g.par_nodes().filter(|(_, n)| n.kind == NodeKind::Symbol && (SymbolKind::parse(n.sub()).is_some_and(|k| k.is_callable()) || name != FOLDED && metric(n, "complexity").is_some()) && ok(n));
        type Row<'a> = (aperture_model::Node<'a>, f64, Vec<(&'static str, serde_json::Value)>);
        let rows: Vec<Row> = functions.filter_map(|(i, n)| {
            // One that is inlined counts in its caller.
            let (value, extra) = match &folded {
                Some(f) if f.is_inlined(i) => return None,
                Some(f) => { let r = f.region(i); (r.cognitive, vec![("single_use_helpers", r.helpers.len().into()), ("other_files", r.other_files(&g, i).into()), ("folded_lines", r.lines.into())]) }
                None => (metric(&n, name)?, vec![]),
            };
            let extra = MEASURED.into_iter().filter(|m| *m != name).filter_map(|m| Some((m, metric(&n, m)?.into()))).chain(extra).collect();
            Some((n, value, extra))
        }).collect();
        let title = if name == FOLDED { "Functions by folded complexity".to_string() } else { format!("Functions by {name}") };
        match cx.params.str("view") {
            "ranking" => Ok(Report::ranking(&title, name, rows.into_iter().map(|(n, v, extra)| rank(&n, v, extra)), cx.params.usize("limit"))),
            "histogram" => Ok(Report::histogram(&title, name, &rows.iter().map(|r| r.1).collect::<Vec<_>>())),
            "treemap" => Ok(Report::new(format!("Code size, colored by highest {name}"), Shape::Tree { root: path_tree({
                let mut by: std::collections::BTreeMap<&str, f64> = Default::default();
                for (n, v, _) in &rows { let e = by.entry(n.path()).or_default(); *e = e.max(*v); }
                g.files().filter(|(_, n)| ok(n) && !n.lang().is_empty()).map(|(_, n)| (n.path().to_string(), String::new(), n.end_line as f64, by.get(n.path()).copied().unwrap_or(0.0), location(&n))).collect()
            }) })),
            v => Err(Error::invalid(format!("view `{v}`; use ranking, histogram or treemap"))),
        }
    }
}

/// The risk profile of the SIG maintainability model: how much of the code
/// stands in functions that are hard to test (Heitlager et al., 2007).
const MODERATE: Limit = Limit::new("moderate_complexity", 10, "Cyclomatic complexity above which `measures` counts a function as moderately complex.").within(1, 1_000_000);
const HIGH: Limit = Limit::new("high_complexity", 20, "Cyclomatic complexity above which `measures` counts a function as complex.").within(1, 1_000_000);
const VERY_HIGH: Limit = Limit::new("very_high_complexity", 50, "Cyclomatic complexity above which `measures` counts a function as untestable.").within(1, 1_000_000);
const COGNITIVE: Limit = Limit::new("high_cognitive", 15, "Cognitive complexity above which `measures` counts a function as hard to follow.").within(1, 1_000_000);
pub const LIMITS: &[&Limit] = &[&MODERATE, &HIGH, &VERY_HIGH, &COGNITIVE];
/// How much of the code stands in functions that are hard to follow once what
/// was only extracted from them is inlined again.
fn above_folded(cx: &AnalysisContext) -> Result<Option<f64>> {
    let (g, most) = (cx.graph()?, cx.limit(&COGNITIVE) as f64);
    let f = Folded::above(cx, most)?;
    let roots: Vec<(f64, f64)> = g.par_nodes().filter(|(i, n)| n.kind == NodeKind::Symbol && SymbolKind::parse(n.sub()).is_some_and(|k| k.is_callable()) && !cx.tests.symbol(n) && !f.is_inlined(*i)).map(|(i, _)| { let r = f.region(i); (r.lines, r.cognitive) }).collect();
    let whole: f64 = roots.iter().map(|r| r.0).sum();
    Ok((whole > 0.0).then(|| roots.iter().filter(|r| r.1 > most).map(|r| r.0).sum::<f64>() / whole))
}
/// Of every function that is no test: its lines, and both complexities.
fn sizes(cx: &AnalysisContext) -> Result<std::sync::Arc<Vec<(f64, usize, f64)>>> {
    cx.shared("sizes of functions", || Ok(cx.graph()?.symbols().map(|x| x.1).filter(|n| SymbolKind::parse(n.sub()).is_some_and(|k| k.is_callable()) && !cx.tests.symbol(n)).filter_map(|n| Some((metric(&n, "lines")?, metric(&n, "complexity")? as usize, metric(&n, "cognitive")?))).collect()))
}
fn above(cx: &AnalysisContext, l: &Limit) -> Result<Option<f64>> {
    let (all, most) = (sizes(cx)?, cx.limit(l));
    let sum = |f: &dyn Fn(usize) -> bool| all.iter().filter(|x| f(x.1)).map(|x| x.0).sum::<f64>();
    let whole = sum(&|_| true);
    Ok((whole > 0.0).then(|| sum(&|c| c > most) / whole))
}
pub fn measures() -> Vec<std::sync::Arc<dyn ProjectMeasure>> {
    fn share(id: &str, l: &Limits, x: &Limit) -> MeasureInfo { MeasureInfo::share(id, &format!("lines in functions of complexity above {}", l.size(x)), Better::Lower) }
    vec![
        measure(|l| share("moderate-complexity", l, &MODERATE), |cx| above(cx, &MODERATE)), measure(|l| share("high-complexity", l, &HIGH), |cx| above(cx, &HIGH)), measure(|l| share("very-high-complexity", l, &VERY_HIGH), |cx| above(cx, &VERY_HIGH)),
        measure(|l| MeasureInfo::count("high-cognitive", &format!("functions of cognitive complexity above {}", l.size(&COGNITIVE)), Better::Lower), |cx| { let most = cx.limit(&COGNITIVE) as f64; Ok(Some(sizes(cx)?.iter().filter(|x| x.2 > most).count() as f64)) }),
        measure(|l| MeasureInfo::share("high-folded", &format!("lines in functions of folded complexity above {}", l.size(&COGNITIVE)), Better::Lower), above_folded),
        measure(|_| MeasureInfo::count("cognitive", "total cognitive complexity", Better::Neither), |cx| Ok(Some(sizes(cx)?.iter().map(|x| x.2).sum()))),
    ]
}
