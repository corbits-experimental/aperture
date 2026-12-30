//! Changes to what others may rely on.

use crate::titled;
use aperture_core::offers::{self, Altered, Offer, Site};
use aperture_core::parameters::Difference;
use aperture_model::*;
use aperture_module_api::*;
use std::collections::BTreeSet;

fn listed(v: &[String], what: &str) -> String { match v { [one] => format!("`{one}`"), v => format!("{}{}", v.iter().take(3).map(|x| format!("`{x}`")).collect::<Vec<_>>().join(", "), if v.len() > 3 { format!(" and {} more {what}", v.len() - 3) } else { String::new() }) } }
fn uses(v: &[Site]) -> String {
    let files: BTreeSet<&str> = v.iter().map(|s| s.path.as_str()).collect();
    format!("{} uses in {} files that this change does not touch, such as {}:{}", v.len(), files.len(), v[0].path, v[0].line)
}
fn finding(a: &Altered) -> Finding {
    let b = &a.before[0];
    let name = if b.qname.is_empty() { &b.name } else { &b.qname };
    let public = !b.package.is_empty();
    let left = if a.left.is_empty() { String::new() } else { format!("; {}", uses(&a.left)) };
    let to = |o: &Offer| Location { id: None, path: o.path.to_string(), line: o.line };
    // Whoever uses a private package is here, and would have been found.
    let mild = |s: Severity| if b.private && a.left.is_empty() { Severity::Note } else { s };
    let (rule, severity, at, message) = match &a.after {
        None => {
            let (rule, how) = match &a.now {
                Some(n) if n.qname != b.qname => ("renamed", format!("is now called {}", n.qname)),
                Some(n) if n.path != b.path => ("moved", format!("is now in {}", n.path)),
                Some(_) => ("removed", "can no longer be reached".into()),
                None => ("removed", "was removed".into()),
            };
            let as_what = if public { format!(", so {} cannot be used any more", listed(&a.before.iter().map(Offer::full).collect::<Vec<_>>(), "names")) } else { String::new() };
            (rule, if a.open { Severity::Warning.min(mild(Severity::Error)) } else { mild(Severity::Error) }, a.now.as_ref().map_or(to(b), to), format!("{} {name} {how}{as_what}{left}{}", b.kind, if a.open { ", unless a supertype outside this project or a function that answers for any name provides it" } else { "" }))
        }
        Some(n) => {
            let harmless = !a.parameters.is_empty() && a.parameters.iter().all(Difference::harmless);
            let breaks = a.parameters.iter().any(Difference::breaks);
            let what = if a.parameters.is_empty() { String::new() } else { format!(": {}", a.parameters.iter().map(Difference::says).collect::<Vec<_>>().join(", ")) };
            let severity = if harmless { Severity::Note } else if breaks && !a.left.is_empty() { Severity::Error } else { mild(Severity::Warning) };
            ("signature", severity, to(n), format!("{name} changed from `{}` to `{}`{what}{}", b.signature, n.signature, if harmless { "" } else { &left }))
        }
    };
    let print = stable_hash_parts(&["api", rule, &b.path, name, &b.signature, a.after.as_ref().map_or("", |n| &n.signature)]);
    Finding::new(format!("api-{rule}"), severity, at, message, format!("{print:016x}"))
}

pub struct ApiChanges;
impl Analysis for ApiChanges {
    fn manifest(&self) -> Manifest {
        let mut m = Manifest::new("api-changes", "What can users of this project's packages, or the rest of the project, no longer do as they did before this change?").group("change").words("breaking change,removed export,signature,semver,public API,compatibility").of_change().param("limit", "rows", 200u64).part_of("review");
        m.details = "Compares the names that each package makes public before and after: a file moved behind an unchanged name is no change. A name that is gone is an error; so is a parameter that is gone or now required while a certain use was left behind, and without one it is a warning. A new optional parameter is a note, and so is what only a private package loses with no use left. What only its own file exports is listed if a use was left behind.".into();
        m
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let c = cx.change()?;
        let d = offers::compare(cx)?;
        let mut items: Vec<Finding> = d.closed.iter().map(|x| {
            let o = &x.example;
            let what = [&*o.package, &*o.entry].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("/");
            let severity = if o.private { Severity::Warning } else { Severity::Error };
            Finding::new("api-closed", severity, Location { id: None, path: o.path.to_string(), line: o.line }, format!("nothing can be imported from `{what}` any more; it offered {} names{}", x.names, x.now.as_ref().map_or(String::new(), |n| format!(", and the package is now called `{n}`"))), format!("{:016x}", stable_hash_parts(&["api", "closed", &what])))
        }).collect();
        items.extend(d.altered.iter().filter(|a| !cx.tests.file(&a.before[0].path)).map(finding));
        items.sort_by(|a, b| b.severity.cmp(&a.severity).then_with(|| (&a.at.path, a.at.line).cmp(&(&b.at.path, b.at.line))));
        let mut r = Report::findings("Changes to what others can use", items, cx.params.usize("limit"));
        if !d.known { r = r.note("No package here says where others enter it, so what is public is unknown: only uses that were left behind are listed."); }
        else if !d.unknown.is_empty() { r = r.note(format!("Unknown where others enter {}: of those, only uses that were left behind are listed.", listed(&d.unknown.into_iter().collect::<Vec<_>>(), "packages"))); }
        Ok(titled(cx, &c, r))
    }
}
