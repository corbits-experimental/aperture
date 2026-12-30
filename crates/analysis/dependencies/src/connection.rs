//! How one part of the project is tied to another: through which names, and
//! the rule that keeps it from growing.

use aperture_core::connection::{self, connection};
use aperture_core::dependence::group;
use aperture_model::*;
use aperture_module_api::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub struct Connection;
impl Analysis for Connection {
    fn manifest(&self) -> Manifest {
        Manifest::new("connection", "What does one directory use of another, through which names, and what else does it lean on?").group("structure").words("tied,coupled,between two directories,budget,boundary,used names")
            .param("path", "the directory or file that uses; without `on`, everything it uses is listed", "").about().param("on", "the directory or file whose names are used", "").takes(Takes::Path)
            .param("reverse", "turn it round: who uses `path`", false).param("tests", "count test code too", false).param("limit", "rows", 40u64)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let clean = |k: &str| cx.params.str(k).trim_end_matches('/').trim_start_matches("./").to_string();
        let (a, b, tests) = (clean("path"), clean("on"), cx.params.bool("tests"));
        if a.is_empty() { return Err(Error::invalid("say what uses: a directory or file")); }
        let (one, back) = (cx.within(&a)?, cx.params.bool("reverse"));
        if b.is_empty() { return around(cx, &a, &one, back, tests); }
        let other = cx.within(&b)?;
        if back { between(cx, (&b, &other), (&a, &one), tests) } else { between(cx, (&a, &one), (&b, &other), tests) }
    }
}
type Place<'a> = (&'a str, &'a dyn Fn(&str) -> bool);
fn s(n: usize) -> &'static str { if n == 1 { "" } else { "s" } }

fn between(cx: &AnalysisContext, (a, from): Place, (b, to): Place, tests: bool) -> Result<Report> {
    // Of a directory and one inside it, the border is that of the inner one.
    // What else stands in both is on neither side.
    let inside = |x: &str, y: &str| y == "." || x.strip_prefix(y).is_some_and(|r| r.starts_with('/'));
    let (inner, outer) = (inside(a, b), inside(b, a));
    let c = connection(cx, &|p| from(p) && (inner || !to(p)), &|p| to(p) && (outer || !from(p)), tests)?;
    let g = cx.graph()?;
    let mut by: BTreeMap<u32, (bool, u32, Vec<&connection::Used>)> = BTreeMap::new();
    for u in &c.uses { let x = by.entry(u.name).or_default(); x.0 |= u.sure; x.1 += u.times; x.2.push(u); }
    let (sure, times) = (by.values().filter(|x| x.0).count(), by.values().filter(|x| x.0).map(|x| x.1).sum::<u32>());
    let (files, may) = c.files(&g);
    let mut title = format!("{a} uses {files} file{} of {b} through {sure} name{}, {times} time{}", s(files), s(sure), s(times as usize));
    if by.len() > sure { title.push_str(&format!(" ({} more only guessed)", by.len() - sure)); }
    if by.is_empty() { title = format!("{a} uses nothing of {b}"); }
    let place = |n: &Node<'_>, line: u32| format!("{}:{line}", n.path());
    let mut rows: Vec<(bool, u32, Vec<Value>)> = by.into_iter().map(|(i, (sure, times, mut v))| {
        let n = g.at(i as usize);
        v.sort_by_key(|u| (std::cmp::Reverse(u.times), g.at(u.by as usize).path()));
        let more = if v.len() > 1 { format!(" and {} more file{}", v.len() - 1, s(v.len() - 1)) } else { String::new() };
        let name = if n.qname().is_empty() { n.name() } else { n.qname() };
        (sure, times, vec![json!(place(&n, n.line)), json!(name), json!(format!("{}{more}", place(&g.at(v[0].by as usize), v[0].line))), json!(times), json!(if sure { "" } else { "guessed" })])
    }).collect();
    rows.sort_by(|x, y| (y.0, y.1).cmp(&(x.0, x.1)).then_with(|| x.2[0].as_str().cmp(&y.2[0].as_str())));
    let most = cx.params.usize("limit");
    let omitted = rows.len().saturating_sub(most) as u64;
    rows.truncate(most);
    let mut r = Report { omitted, ..Report::new(title, Shape::Table { columns: ["defined in", "name", "used by", "uses", ""].map(String::from).to_vec(), rows: rows.into_iter().map(|r| r.2).collect() }) };
    if c.unused > 0 { r = r.note(format!("{} import{} without a known use, such as passing a name on, {} not counted.", c.unused, s(c.unused), if c.unused == 1 { "is" } else { "are" })); }
    if c.tests > 0 { r = r.note(format!("{} more name{} used by test code alone (tests=true).", c.tests, if c.tests == 1 { " is" } else { "s are" })); }
    if may == 0 { return Ok(r); }
    let id: String = format!("{a}-uses-{b}").chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    let query = format!("find files h where h in \"{b}\"{} and (anything f where f in \"{a}\"{}{}) uses h", if inner { format!(" and not h in \"{a}\"") } else { String::new() }, if outer { format!(" and not f in \"{b}\"") } else { String::new() }, if tests { "" } else { " and not f.is_test" });
    Ok(r.note(format!("To keep it from growing, in aperture.toml:\n\n[[rule]]\nid = \"{id}\"\nquery = '{query}'\nat_most = {files}\nmessage = \"{a} may use at most {files} file{} of {b}\"\nseverity = \"error\"\n", s(files))))
}

/// Every part that a directory uses, or that uses it.
fn around(cx: &AnalysisContext, a: &str, one: &dyn Fn(&str) -> bool, back: bool, tests: bool) -> Result<Report> {
    let (inside, outside) = (|p: &str| one(p), |p: &str| !one(p));
    let c = if back { connection(cx, &outside, &inside, tests)? } else { connection(cx, &inside, &outside, tests)? };
    let g = cx.graph()?;
    // Parts of the size of this one.
    let depth = a.split('/').count() - usize::from(g.files().any(|(_, n)| n.path() == a) && a.contains('/'));
    let mut parts: BTreeMap<String, (BTreeSet<u32>, BTreeSet<&str>, u32)> = BTreeMap::new();
    for u in c.uses.iter().filter(|u| u.sure) {
        let file = if back { g.at(u.by as usize).path() } else { g.at(u.name as usize).path() };
        let p = parts.entry(group(file, depth)).or_default();
        p.0.insert(u.name);
        p.1.insert(file);
        p.2 += u.times;
    }
    let mut rows: Vec<_> = parts.into_iter().map(|(p, (names, files, times))| (names.len(), files.len(), p, times)).collect();
    rows.sort_by(|x, y| (y.0, y.1).cmp(&(x.0, x.1)).then_with(|| x.2.cmp(&y.2)));
    let most = cx.params.usize("limit");
    let first = rows.first().map(|r| r.2.clone());
    let omitted = rows.len().saturating_sub(most) as u64;
    let rows: Vec<Vec<Value>> = rows.into_iter().take(most).map(|(names, files, p, times)| vec![json!(p), json!(names), json!(files), json!(times)]).collect();
    let title = if back { format!("What uses {a}") } else { format!("What {a} uses") };
    let mut r = Report { omitted, ..Report::new(title, Shape::Table { columns: [if back { "used by" } else { "part" }, "names", "files", "uses"].map(String::from).to_vec(), rows }) };
    if c.tests > 0 { r = r.note(format!("{} more names are used by test code alone (tests=true).", c.tests)); }
    let guessed = c.uses.iter().filter(|u| !u.sure).map(|u| u.name).collect::<BTreeSet<_>>().len();
    if guessed > 0 { r = r.note(format!("Not counted: {guessed} names whose use is only guessed.")); }
    Ok(match first { Some(p) if p != "." => { let (x, y) = if back { (p.as_str(), a) } else { (a, p.as_str()) }; r.next("connection", &[("path", x), ("on", y)], "names each thing that is used") } Some(_) => r, None => r.note("Nothing.") })
}
