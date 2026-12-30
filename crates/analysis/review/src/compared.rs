//! What the change made better or worse, compared with the version before it.

use crate::titled;
use aperture_core::drift::{drift, grown};
use aperture_core::folded::Folded;
use aperture_core::copies::{ALIKE, Form, LEAST, closest, forms};
use aperture_core::past;
use aperture_core::unused::{self, Known, Users};
use aperture_model::*;
use aperture_module_api::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The path and the name of a function.
type Place = (String, String);

fn table(cx: &AnalysisContext, title: &str, columns: &[&str], mut rows: Vec<Vec<Value>>, all: usize) -> Report {
    rows.truncate(cx.params.usize("limit"));
    Report { omitted: all.saturating_sub(rows.len()) as u64, ..Report::new(title, Shape::Table { columns: columns.iter().map(|c| c.to_string()).collect(), rows }) }
}
fn to_from(a: f64, b: f64) -> Value { if a == b { json!(b) } else { json!(format!("{a} → {b}")) } }

/// If folded complexity fell by less than this share of what cognitive did,
/// the change moved complexity and did not remove it.
const MOVED: f64 = 1.0 / 3.0;
pub struct ComplexityChanged;
impl Analysis for ComplexityChanged {
    fn manifest(&self) -> Manifest {
        let mut m = Manifest::new("complexity-changed", "Which functions did this change make harder or easier to follow?").group("change").words("simplified,harder,easier,cognitive").of_change().param("growth", "ignore smaller differences", 5u64).param("limit", "rows", 20u64).part_of("review");
        m.details = "`folded` is the cognitive complexity with every single-use helper that the change adds inlined into its caller. A function counts as `moved`, not as `easier`, if that fell by less than a third as much as `cognitive`: its complexity went into the helpers.".into();
        m
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (c, g, least) = (cx.change()?, cx.graph()?, cx.params.usize("growth") as f64);
        // What is a problem is listed there.
        let listed: BTreeSet<NodeId> = match (cx.run)("complexity-grew", json!({ "from": cx.params.str("from"), "to": cx.params.str("to"), "limit": usize::MAX })) { Ok(Report { shape: Shape::Findings { items }, .. }) if cx.nested => items.iter().filter_map(|f| f.at.id).collect(), _ => BTreeSet::new() };
        let added = c.all.symbols.iter().filter(|s| s.change == "added").filter_map(|s| g.idx(s.id?)).collect();
        let folded = Folded::of_helpers(cx, &added)?;
        let mut rows: Vec<(f64, &str, Vec<Value>)> = c.all.symbols.iter().filter(|s| !matches!(s.change.as_str(), "added" | "removed") && s.complexity.0 > 0).filter_map(|s| {
            let n = s.id.and_then(|i| g.node(i)).filter(|n| !listed.contains(&n.id) && !cx.tests.symbol(n))?;
            let (a, b) = (s.complexity.0 as f64, s.complexity.1 as f64);
            let now = metric(&n, "cognitive").unwrap_or(0.0);
            let was = s.measured.iter().find(|m| m.0 == "cognitive").map_or(now, |m| m.1);
            let by = if (now - was).abs() > (b - a).abs() { now - was } else { b - a };
            if by.abs() < least { return None; }
            let i = g.idx(n.id)?;
            let r = folded.region(i);
            let change = if by > 0.0 { "harder" } else if !r.helpers.is_empty() && was - r.cognitive < (was - now) * MOVED { "moved" } else { "easier" };
            let helpers = match (r.helpers.len(), r.other_files(&g, i)) { (0, _) => String::new(), (k, 0) => k.to_string(), (k, 1) => format!("{k}, in 1 other file"), (k, f) => format!("{k}, in {f} other files") };
            Some((by, n.path(), vec![json!(change), json!(s.name), json!(format!("{}:{}", n.path(), n.line)), to_from(a, b), to_from(was, now), to_from(was, r.cognitive), json!(helpers)]))
        }).collect();
        rows.sort_by(|a, b| b.0.abs().total_cmp(&a.0.abs()).then(a.1.cmp(b.1)));
        let all = rows.len();
        Ok(titled(cx, &c, table(cx, "Functions that got harder or easier", &["change", "function", "at", "complexity", "cognitive", "folded", "new single-use helpers"], rows.into_iter().map(|r| r.2).collect(), all)))
    }
}

pub struct ImportsChanged;
impl Analysis for ImportsChanged {
    fn manifest(&self) -> Manifest { Manifest::new("imports-changed", "Which dependencies between files are new, and which are gone?").group("change").words("new imports,coupling,removed imports,started or stopped importing,architecture diff").of_change().param("limit", "rows", 20u64).part_of("review") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (c, d) = (cx.change()?, drift(cx)?);
        // Those of a file that is new or gone follow from that.
        let both = |f: &str| d.before.files.contains(f) && d.now.files.contains(f);
        let row = |w: &str, ((a, b), at): (&(String, String), &Location)| vec![json!(w), json!(format!("{a}:{}", at.line)), json!(b)];
        let rows: Vec<_> = d.came.iter().filter(|x| both(&x.0.0)).map(|x| row("new", x)).chain(d.went.iter().filter(|x| both(&x.0.0)).map(|x| row("gone", x))).collect();
        let (all, rest) = (rows.len(), d.came.len() + d.went.len() - rows.len());
        let r = table(cx, "Imports that came and went", &["change", "from", "to"], rows, all);
        Ok(titled(cx, &c, if rest > 0 && all > 0 { r.note(format!("{rest} more are of files that are new or gone.")) } else { r }))
    }
}

pub struct ReachGrew;
impl Analysis for ReachGrew {
    fn manifest(&self) -> Manifest { Manifest::new("reach-grew", "Which files depend on much more than before, and because of which import?").group("change").words("transitive dependencies,coupling,build time,heavy import").of_change().param("growth", "ignore smaller growth, in files", 5u64).param("limit", "rows", 20u64).part_of("review") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (c, d) = (cx.change()?, drift(cx)?);
        let (v, all) = grown(cx, &d, cx.params.usize("growth"), cx.params.usize("limit"));
        let rows = v.into_iter().map(|g| vec![json!(g.file), json!(g.before), json!(g.now), json!(g.because.map_or("several imports together".into(), |((a, b), at)| if a == g.file { format!("line {}, {b}", at.line) } else { format!("{a}:{}, {b}", at.line) })), json!(g.users)]).collect();
        Ok(titled(cx, &c, table(cx, "Files that reach much more than before", &["file", "files before", "now", "because of", "files that use it"], rows, all)))
    }
}

pub struct CopiesRemoved;
impl Analysis for CopiesRemoved {
    fn manifest(&self) -> Manifest { Manifest::new("copies-removed", "Which copies of functions did this change take away?").group("change").words("deduplicated,duplicates removed").of_change().param("least", "ignore smaller functions, in tokens", LEAST as u64).param("limit", "rows", 20u64).part_of("review") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (c, least) = (cx.change()?, cx.params.usize("least"));
        let function = |s: &SymbolChange| SymbolKind::parse(&s.kind).is_some_and(|k| k.is_callable());
        let gone: BTreeSet<Place> = c.all.symbols.iter().filter(|s| s.change == "removed" && function(s)).map(|s| (s.path.clone(), s.name.clone())).collect();
        // Of each that is gone, what it was a copy of.
        let was: Vec<(Place, Place)> = if gone.is_empty() { vec![] } else { past::at(cx, &c.from, move |cx| {
            let g = cx.graph()?;
            let place = |f: &Form| (f.node.path().to_string(), f.node.qname().to_string());
            let (gone, rest): (Vec<Form>, Vec<Form>) = forms(cx, &g, least, |n| !cx.tests.symbol(n)).into_iter().partition(|f| gone.contains(&place(f)));
            Ok(gone.iter().filter_map(|f| Some((place(f), place(closest(cx, f, &rest, ALIKE)?.1)))).collect())
        })? };
        let now: BTreeMap<Place, Place> = c.all.symbols.iter().filter(|s| s.change != "removed").map(|s| ((s.old_path.clone().unwrap_or_else(|| s.path.clone()), s.old_name.clone().unwrap_or_else(|| s.name.clone())), (s.path.clone(), s.name.clone()))).collect();
        let mut rows: Vec<Vec<Value>> = was.into_iter().map(|((p, n), like)| { let (at, kept) = now.get(&like).unwrap_or(&like); vec![json!(n), json!(p), json!(kept), json!(at)] }).collect();
        rows.sort_by_key(|r| r[..2].iter().map(|v| v.to_string()).collect::<Vec<_>>());
        let all = rows.len();
        Ok(titled(cx, &c, table(cx, "Copies that are gone", &["removed", "from", "same as", "in"], rows, all)))
    }
}

/// What the change left behind: nothing uses it any more, though it was used
/// before; or it came with the change, and nothing uses it yet.
pub struct LostUses;
impl Analysis for LostUses {
    fn manifest(&self) -> Manifest {
        let mut m = Manifest::new("lost-uses", "What did this change leave behind that nothing uses any more, or add that nothing uses?").group("change").words("leftover,dead code,unused after,last caller removed,replaced but kept,orphaned").of_change().param("unsure", "also list what a use may mean that could not be linked", false).param("limit", "rows", 50u64).part_of("review");
        m.details = "Compares who uses each symbol before and after, so it also finds what an export hides from `unused`, in files that the change does not touch, too. What lost its last use is a warning, unless other projects may use it; so is what only tests use now. What only such leftovers use can go with them, and is a note; so is what is new and unused, or used by tests alone. Members of types are left out, as they may satisfy an interface.".into();
        m
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (c, unsure, mut maybe) = (cx.change()?, cx.params.bool("unsure"), 0);
        let (was, is) = past::both(cx, unused::known)?;
        // Where each was, if it moved or has another name.
        let old: BTreeMap<(&str, &str), Place> = c.all.symbols.iter().filter(|s| s.old_path.is_some() || s.old_name.is_some()).map(|s| ((s.path.as_str(), s.name.as_str()), (s.old_path.clone().unwrap_or_else(|| s.path.clone()), s.old_name.clone().unwrap_or_else(|| s.name.clone())))).collect();
        let files: BTreeMap<&str, &str> = c.all.files.iter().filter_map(|f| Some((f.path.as_str(), f.old_path.as_deref()?))).collect();
        // Of several under one name, that one is used is enough.
        let mut before: BTreeMap<(&str, &str), Users> = BTreeMap::new();
        for k in &was { let u = before.entry((&k.path, &k.name)).or_insert(k.users); *u = k.users.max(*u); }
        let mut now: BTreeMap<(&str, &str), (Users, &Known)> = BTreeMap::new();
        for k in &is { let u = now.entry((&k.path, &k.name)).or_insert((k.users, k)); u.0 = k.users.max(u.0); }
        let (mut items, mut gone) = (vec![], vec![]);
        for ((path, name), (users, k)) in now {
            if users == Users::Code { continue; }
            let from = old.get(&(path, name)).cloned().unwrap_or_else(|| (files.get(path).unwrap_or(&path).to_string(), name.to_string()));
            let then = before.get(&(from.0.as_str(), from.1.as_str())).copied();
            let (rule, what) = match (then, users) {
                (Some(Users::Code), Users::Tests) => ("only-tests-use", "is used by tests alone now"),
                (Some(Users::Code | Users::Tests), Users::Nobody) => ("lost-last-use", "lost its last use"),
                (None, Users::Nobody) if k.offered != Some(true) => ("added-unused", "is new, and nothing uses it"),
                (None, Users::Tests) if k.offered != Some(true) => ("added-for-tests", "is new, and only tests use it"),
                _ => continue,
            };
            if k.doubted && !unsure { maybe += 1; continue; }
            let severity = if then.is_some() && k.offered == Some(false) { Severity::Warning } else { Severity::Note };
            if then.is_some() { gone.extend(is.iter().position(|o| std::ptr::eq(o, k))); }
            let others = if k.offered == Some(false) { "" } else { ", unless other projects use it" };
            items.push(Finding { guessed: k.doubted, ..Finding::new(rule, severity, k.at.clone(), format!("{} {name} {what}{others}", k.kind), format!("{:016x}", stable_hash_parts(&[rule, path, name]))) });
        }
        for (f, root) in unused::followers(&is, &gone) {
            let k = &is[f];
            items.push(Finding::new("only-leftovers-use", Severity::Note, k.at.clone(), format!("{} {} is used by leftovers alone, from {} on", k.kind, k.name, is[root].name), format!("{:016x}", stable_hash_parts(&["only-leftovers-use", &k.path, &k.name]))));
        }
        items.sort_by(|a, b| b.severity.cmp(&a.severity).then_with(|| b.rule.cmp(&a.rule)).then_with(|| (&a.at.path, a.at.line).cmp(&(&b.at.path, b.at.line))));
        let r = Report::findings("Left without a use", items, cx.params.usize("limit"));
        Ok(titled(cx, &c, if maybe > 0 { r.note(format!("{maybe} more are left out: something of their name is used, and could not be linked; `unsure=true` lists them.")) } else { r }))
    }
}
