//! Rules under one name: those of a project, and ready-made checks, which are
//! nothing but a file of rules. `checks/*.toml` holds ours; a project writes
//! its own as `[[check]]`, or lists files like these in `check_files`.
//!
//! How a rule finds what it finds is not known here: parts of `rules` do that,
//! one for each way to write a rule.

mod budgets;
pub use budgets::Budgets;

use aperture_model::*;
use aperture_module_api::toml_value::{Check as Text, Config, Rule};
use aperture_module_api::*;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

const READY: &[&str] = &[include_str!("../checks/resource-leaks.toml"), include_str!("../checks/stale-abort-check.toml")];
/// One of our own.
pub fn ready(id: &str) -> Check { READY.iter().map(|t| Check::new(read(t).expect("a check of ours can be read")).expect("and is right")).find(|c| c.0.id == id).expect("there is such a check") }
pub fn read(text: &str) -> Result<Text> { toml::from_str(text).map_err(|e| Error::invalid(e.to_string())) }

fn params(m: Manifest) -> Manifest { rule_params(m).param("examples", "try the rules on their own examples instead of on the project", false) }

/// The rules of a project, however each is written.
pub struct Rules;
impl Analysis for Rules {
    fn applies(&self, c: &Config) -> bool { c.rules.iter().any(|r| r.at_most.is_none()) }
    fn manifest(&self) -> Manifest { params(Manifest::new("rules", "Where does code break this project's own rules, the [[rule]] entries in aperture.toml?").group("quality").words("conventions,project rules,forbidden code")).part_of("problems") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        if cx.config.rules.is_empty() { return Err(Error::invalid("aperture.toml has no [[rule]]; each needs an id, a message, and a pattern with its language or a query")); }
        found(cx, "Project rules", &cx.config.rules, "")
    }
}

pub struct Check(Text);
impl Check {
    pub fn new(c: Text) -> Result<Self> {
        if c.rules.is_empty() { return Err(Error::invalid(format!("check {}: it has no [[rule]]", c.id))); }
        for r in &c.rules { r.check().map_err(|e| Error::invalid(format!("check {}: {e}", c.id)))?; }
        Ok(Check(c))
    }
}
impl Analysis for Check {
    fn manifest(&self) -> Manifest {
        let mut m = params(Manifest::new(&self.0.id, &self.0.question));
        m.part_of = self.0.part_of.clone();
        (m.group, m.words) = (self.0.group.clone(), self.0.words.clone());
        // As it is written, to copy and adapt.
        m.details = self.0.rules.iter().map(|r| if r.query.is_empty() { format!("rule {}, for {}:\n\n{}", r.id, r.language, r.pattern.trim()) } else { format!("rule {}:\n\n{}", r.id, r.query.trim()) }).collect::<Vec<_>>().join("\n\n");
        m
    }
    fn rules(&self) -> &[Rule] { &self.0.rules }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> { found(cx, &self.0.question, &self.0.rules, &self.0.id) }
}

fn found(cx: &AnalysisContext, title: &str, rules: &[Rule], of: &str) -> Result<Report> {
    let only = cx.params.str("rule");
    if !only.is_empty() && !rules.iter().any(|r| r.id == only) { return Err(Error::not_found(format!("rule `{only}`; there are: {}", rules.iter().map(|r| r.id.as_str()).collect::<Vec<_>>().join(", ")))); }
    for r in rules { r.check()?; }
    if cx.params.bool("examples") { return tried(cx, rules.iter().filter(|r| only.is_empty() || r.id == only)); }
    let (items, notes) = cx.merge(cx.parts_of("rules", &[("limit", 100_000.into()), ("of", of.into())]), &|_, _| true);
    let mut r = Report::findings(title, items, cx.params.usize("limit"));
    r.notes = notes;
    Ok(r)
}

/// Does this line say that something is to be found in it?
fn marked(line: &str) -> bool { line.trim_end().strip_suffix("found").is_some_and(|l| { let l = l.trim_end(); l.ends_with("//") || l.ends_with('#') }) }

/// What rules find in their examples, against what these say.
fn tried<'r>(cx: &AnalysisContext, rules: impl Iterator<Item = &'r Rule>) -> Result<Report> {
    let (mut wrong, mut n, mut without) = (vec![], 0, vec![]);
    for r in rules {
        if r.examples.is_empty() { without.push(r.id.as_str()); continue; }
        n += r.examples.len();
        let says: BTreeSet<(String, u32)> = r.examples.iter().flat_map(|e| e.code.lines().zip(1..).filter(|l| marked(l.0)).map(|l| (e.file.clone(), l.1))).collect();
        let (id, rule) = (cx.id.to_string(), r.id.clone());
        let out: Arc<Mutex<BTreeSet<(String, u32)>>> = Default::default();
        let to = out.clone();
        (cx.open)(r.examples.iter().map(|e| (e.file.clone(), e.code.clone().into_bytes())).collect(), Box::new(move |cx| {
            let r = (cx.run)(&id, serde_json::json!({ "rule": rule }))?;
            let Shape::Findings { items } = r.shape else { return Err(Error::invalid("rules give findings")) };
            // A rule that could not run has not found anything.
            if let Some(f) = items.iter().find(|f| f.at.path.is_empty()) { return Err(Error::invalid(f.message.clone())); }
            *to.lock().unwrap() = items.into_iter().map(|f| (f.at.path, f.at.line)).collect();
            Ok(())
        }))?;
        let got = out.lock().unwrap();
        let code = |p: &str, l: u32| r.examples.iter().find(|e| e.file == p).and_then(|e| e.code.lines().nth(l as usize - 1)).unwrap_or("").trim().to_string();
        for (all, but, what) in [(&says, &*got, "is not found, and should be"), (&*got, &says, "is found, and should not be")] {
            for (p, l) in all.difference(but) { wrong.push(Finding::new(&r.id, Severity::Error, Location::of(p.as_str(), *l), format!("this example {what}: {}", code(p, *l)), format!("{}:{p}:{l}", r.id))); }
        }
    }
    let good = wrong.is_empty();
    let mut out = Report::findings("Examples of the rules", wrong, cx.params.usize("limit"));
    if good && n > 0 { out = out.note(format!("All {n} examples hold.")); }
    if !without.is_empty() { out = out.note(format!("Without an example: {}.", without.join(", "))); }
    Ok(out)
}
