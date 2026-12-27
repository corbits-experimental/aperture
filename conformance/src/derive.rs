//! What follows from what an oracle says: who calls, what nothing uses, and
//! which files depend on each other in a circle.
//!
//! For this the oracles add facts `in`: the definitions around each name, by
//! their places, `fn=` before a function and `member` for a part of a type.
//! They are not kept.
use crate::{Expected, parse};
use std::collections::{BTreeMap, BTreeSet};

fn line_of(place: &str) -> &str { place.rsplit_once(':').map_or(place, |p| p.0) }
fn file_of(place: &str) -> &str { place.split(':').next().unwrap_or(place) }
/// Without how sure it is, unless it may be left out.
fn sure(a: &str) -> Option<&str> { (!a.contains('=') && !matches!(a, "outside" | "unknown" | "either")).then_some(a) }

/// Names that are run by the language or a test runner.
pub fn is_entry(name: &str) -> bool { matches!(name, "main" | "init" | "_" | "default") || name.starts_with("__") || name.starts_with("test") || name.starts_with("Test") }

pub fn derive(lines: Vec<String>) -> Vec<String> {
    let all: Vec<Expected> = lines.iter().filter_map(|l| parse(l)).collect();
    let around: BTreeMap<(&str, &str), &BTreeSet<String>> = all.iter().filter(|e| e.facet == "in").map(|e| ((e.place.as_str(), e.name.as_str()), &e.answers)).collect();
    if around.is_empty() { return lines; }
    let mut out: Vec<String> = lines.iter().filter(|l| l.split('\t').nth(1) != Some("in")).cloned().collect();
    out.retain(|l| l.split('\t').nth(1) != Some("offers"));
    let mut say = |case: &str, facet: &str, place: &str, name: &str, answers: &str| out.push([case, facet, place, name, answers].join("\t"));
    let uses: Vec<&Expected> = all.iter().filter(|e| matches!(e.facet.as_str(), "use" | "call")).collect();
    for e in uses.iter().filter(|e| e.facet == "call" && e.answers.iter().any(|a| sure(a).is_some())) {
        let Some(v) = around.get(&(e.place.as_str(), e.name.as_str())) else { continue };
        // The innermost of several begins last.
        let of = v.iter().filter_map(|a| a.strip_prefix("fn=")).max_by_key(|p| p.rsplit(':').next().and_then(|n| n.parse::<u32>().ok()));
        say(&e.case, "caller", &e.place, &e.name, of.unwrap_or("top"));
    }
    // Of what a package offers the oracles list all, by `offers`: the rest is
    // not. `top`: of what stands in a type they say nothing.
    let offered: BTreeSet<(&str, &str)> = all.iter().filter(|e| e.facet == "public").map(|e| (line_of(&e.place), e.name.as_str())).collect();
    for o in all.iter().filter(|e| e.facet == "offers") {
        for d in all.iter().filter(|d| d.facet == "def" && d.place.strip_prefix(o.place.as_str()).is_some_and(|r| r.starts_with('/')) && !d.answers.iter().any(|a| a == "module" || a.contains('='))) {
            let member = d.answers.contains("field") || around.get(&(d.place.as_str(), d.name.as_str())).is_some_and(|v| v.contains("member"));
            if o.answers.contains("top") && member || offered.contains(&(line_of(&d.place), d.name.as_str())) { continue }
            say(&d.case, "public", &d.place, &d.name, "no");
        }
    }
    let kinds: BTreeMap<&str, Vec<&Expected>> = all.iter().filter(|e| e.facet == "def").fold(BTreeMap::new(), |mut m, e| { m.entry(line_of(&e.place)).or_insert_with(Vec::new).push(e); m });
    for d in all.iter().filter(|e| e.facet == "def") {
        let at = line_of(&d.place);
        let part = |k: &str| d.answers.contains(k);
        let Some(v) = around.get(&(d.place.as_str(), d.name.as_str())) else { continue };
        // Several on one line cannot be told apart by their places.
        if v.contains("member") || part("field") || part("enum_member") || part("module") || is_entry(&d.name) || d.answers.iter().any(|a| a.contains('=')) || kinds[at].len() > 1 { continue }
        let (mut used, mut maybe) = (false, false);
        for u in &uses {
            let within = around.get(&(u.place.as_str(), u.name.as_str())).is_some_and(|v| v.iter().any(|a| a.trim_start_matches("fn=") == at));
            if within { continue }
            for a in &u.answers { if a == at { used = true; } else if a.split_once('=').is_some_and(|x| x.1 == at) || a == "unknown" && u.case == d.case && u.name == d.name { maybe = true; } }
        }
        if used || !maybe { say(&d.case, "unused", &d.place, &d.name, if used { "no" } else { "yes" }); }
    }
    // Files that lead to each other. What a module names inside itself is none
    // of that, nor is a member of something that came from elsewhere.
    let members: BTreeSet<&str> = all.iter().filter(|e| e.facet == "def" && (e.answers.contains("field") || e.answers.contains("enum_member") || around.get(&(e.place.as_str(), e.name.as_str())).is_some_and(|v| v.contains("member")))).map(|e| line_of(&e.place)).collect();
    let nested: BTreeSet<&str> = all.iter().filter(|e| e.facet == "def" && e.answers.contains("module")).map(|e| line_of(&e.place)).collect();
    let mut to: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for e in &all {
        let (from, rust) = (file_of(&e.place), file_of(&e.place).ends_with(".rs"));
        // Files of a Go package are one, and packages have no circles.
        if from.ends_with(".go") || e.facet == "import" && (rust || nested.contains(e.place.as_str())) || !matches!(e.facet.as_str(), "import" | "use" | "call") { continue }
        for a in e.answers.iter().filter_map(|a| sure(a)) { let b = file_of(a); if b != from && !(e.facet != "import" && (members.contains(a) || nested.contains(a) || rust && a.ends_with(":1") && !kinds.contains_key(a))) { to.entry(from).or_default().insert(b); } }
    }
    let reach = |a: &str| { let mut seen: BTreeSet<&str> = BTreeSet::new(); let mut next: Vec<&str> = to.get(a).into_iter().flatten().copied().collect(); while let Some(x) = next.pop() { if seen.insert(x) { next.extend(to.get(x).into_iter().flatten()); } } seen };
    let far: BTreeMap<&str, BTreeSet<&str>> = to.keys().map(|a| (*a, reach(a))).collect();
    for (a, r) in &far {
        let v: Vec<&str> = r.iter().copied().filter(|b| b != a && far.get(b).is_some_and(|x| x.contains(a))).collect();
        if !v.is_empty() { say(a.split('/').next().unwrap_or(""), "cycle", a, "-", &v.join(" ")); }
    }
    out.sort();
    out
}
