//! Rules with `at_most`: so many are fine, and none may be added. What each
//! rule counts is found the way all rules find things.

use aperture_core::past;
use aperture_model::*;
use aperture_module_api::toml_value::Config;
use aperture_module_api::*;
use std::collections::{BTreeMap, BTreeSet};

pub struct Budgets;
impl Analysis for Budgets {
    fn applies(&self, c: &Config) -> bool { c.rules.iter().any(|r| r.at_most.is_some()) }
    fn manifest(&self) -> Manifest {
        Manifest::new("budgets", "Which limits set by a [[rule]] with `at_most` are exceeded? In a review: which did this change make worse?").group("quality").words("at_most,ratchet,limit,quota,may use at most")
            .of_change().param("rule", "one rule's id, or empty for all", "").param("limit", "rows", 200u64).part_of("problems")
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let only = cx.params.str("rule");
        let rules: Vec<_> = cx.config.rules.iter().filter_map(|r| Some((r, r.at_most? as usize))).filter(|(r, _)| only.is_empty() || r.id == only).collect();
        if rules.is_empty() { return Err(Error::invalid("no such [[rule]] with `at_most` in aperture.toml; `connection` prints one that fits")); }
        let (mut over, mut notes) = (vec![], vec![]);
        for (r, most) in rules {
            r.check()?;
            let v = counted(cx, &r.id)?;
            let sure = v.iter().filter(|f| !f.guessed).count();
            notes.push(format!("{}: {sure}{}, at most {most}.", r.id, if v.len() > sure { format!(", possibly {}", v.len()) } else { String::new() }));
            if v.len() > most { over.push((r, most, sure, v)); }
        }
        // A review asks what the change made worse; alone, all that is over.
        let compare = cx.nested || !cx.params.str("from").is_empty();
        let mut before: BTreeMap<String, Vec<Finding>> = BTreeMap::new();
        if compare && !over.is_empty() {
            let ids: Vec<String> = over.iter().map(|x| x.0.id.clone()).collect();
            before = past::at(cx, &cx.change()?.from, move |old| ids.into_iter().map(|id| Ok((id.clone(), counted(old, &id)?))).collect())?;
        }
        let mut items = vec![];
        for (r, most, sure, now) in over {
            let was = before.get(&r.id).map(|v| (v.iter().filter(|f| !f.guessed).count(), v.len(), v.iter().map(|f| f.fingerprint.as_str()).collect::<BTreeSet<_>>()));
            let broken = sure > most;
            if let Some((s, all, _)) = &was && !(if broken { sure > *s } else { now.len() > *all }) { continue; }
            let new: Vec<&Finding> = now.iter().filter(|f| was.as_ref().is_none_or(|w| !w.2.contains(f.fingerprint.as_str()))).collect();
            let count = if now.len() > sure { format!("{sure} found, possibly {}", now.len()) } else { format!("{sure} found") };
            let since = was.as_ref().map_or(String::new(), |w| format!(", {} before", w.0));
            let names = |v: &[&Finding]| v.iter().take(3).map(|f| f.at.path.as_str()).collect::<Vec<_>>().join(", ") + if v.len() > 3 { ", …" } else { "" };
            let which = if was.is_some() && !new.is_empty() { format!("; new: {}", names(&new)) } else { String::new() };
            let at = new.first().or(now.iter().collect::<Vec<_>>().first()).map(|f| f.at.clone()).unwrap_or_default();
            // More than the limit only if guesses are right: worth a look.
            let severity = if broken { r.check()? } else { Severity::Note };
            items.push(Finding { guessed: !broken, ..Finding::new(&r.id, severity, at, format!("{} ({count}, at most {most}{since}{which})", r.message), format!("budget:{}", r.id)) });
        }
        let first = items.first().map(|f| f.rule.clone());
        let mut out = Report::findings("Limits that are exceeded", items, cx.params.usize("limit"));
        out.notes = notes;
        Ok(match first { Some(id) => out.next("rules", &[("rule", &id)], "lists what it counts"), None => out })
    }
}
/// All that a rule finds. One that cannot run has no count.
fn counted(cx: &AnalysisContext, id: &str) -> Result<Vec<Finding>> {
    let mut v = vec![];
    for p in cx.parts_of("rules", &[("limit", usize::MAX.into()), ("rule", id.into()), ("path", "".into()), ("of", "".into())]) {
        let Shape::Findings { items } = p.result?.shape else { continue };
        v.extend(items);
    }
    Ok(v)
}
