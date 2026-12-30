//! Rules of a project that are written in the query language: whatever the
//! query finds is a finding, and a path shows each of its steps.

use crate::answer::{Sure, Thing};
use crate::ask::Ask;
use aperture_model::*;
use aperture_module_api::*;

pub struct QueryRules { pub ask: Ask }
impl Analysis for QueryRules {
    fn manifest(&self) -> Manifest {
        way_params(Manifest::new("query-rules", "What does the `query` of a rule find?").group("search")).param("commits", "how much history to know", 1_000_000u64)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let limit = cx.params.usize("limit");
        let (mut items, mut notes) = (vec![], vec![]);
        for (r, here) in cx.rules(|r| !r.query.is_empty())? {
            if let Err(e) = self.find(cx, r, &*here, &mut items, &mut notes) { items.push(failed(&r.id, e.to_string())); }
        }
        Ok(Report { notes, ..Report::findings("Rules by query", items, limit) })
    }
}
impl QueryRules {
    fn find(&self, cx: &AnalysisContext, r: &toml_value::Rule, here: &dyn Fn(&str) -> bool, items: &mut Vec<Finding>, notes: &mut Vec<String>) -> Result<()> {
        let limit = cx.params.usize("limit");
        let severity = r.check()?;
        let err = |e: Error| Error::invalid(format!("rule {}: {e}", r.id));
        // Those left out below must not take the room of others.
        let most = if r.certain { limit.max(100_000) } else { limit };
        let t = self.ask.answer(cx, &r.query, most, cx.params.usize("commits"), true).map_err(err)?;
        if t.found.len() < t.rows.len() { return Err(err(Error::invalid("a rule points to places, so its query cannot `group by`"))); }
        if t.more > 0 && r.at_most.is_none() { notes.push(format!("Rule {} found {} more.", r.id, t.more)); }
        for (f, sure) in t.found.into_iter().zip(&t.sure) {
            if r.certain && *sure == Sure::Possibly { continue; }
            let Some((_, first)) = f.things.first() else { continue };
            let at = place(first);
            if !here(&at.path) { continue; }
            let mut message = r.message.clone();
            let mut names: Vec<_> = f.things.iter().collect();
            names.sort_by_key(|n| std::cmp::Reverse(n.0.len()));
            for (n, t) in names { message = message.replace(&format!("${n}"), &t.label); }
            // What rests on a guess is worth a look, not an alarm.
            let (severity, message) = match sure { Sure::Yes => (severity, message), Sure::Likely => (severity, format!("{message} (likely)")), Sure::Possibly => (Severity::Note, format!("{message} (possibly)")) };
            let id = stable_hash_parts(&[&r.id, &f.things.iter().map(|t| t.1.key.as_str()).collect::<Vec<_>>().join("\n")]);
            let mut trail: Vec<Step> = f.trail.iter().filter_map(|(t, s)| {
                // Steps say where they are themselves: `x (src/a.ts:3)`.
                let (label, at) = match t.label.strip_suffix(')').and_then(|l| l.rsplit_once(" (")) { Some((l, p)) if t.place.is_empty() => (l, spot(p)), _ => (t.label.as_str(), place(t)) };
                (!at.path.is_empty()).then(|| Step { at, says: match s { Sure::Yes => label.into(), s => format!("{label}, {}", s.word()) } })
            }).collect();
            trail.dedup();
            items.push(Finding { trail, guessed: *sure == Sure::Possibly, ..Finding::new(&r.id, severity, at, message, format!("{id:016x}")) });
        }
        Ok(())
    }
}
fn place(t: &Thing) -> Location { spot(&t.place) }
/// `src/a.ts:3`
fn spot(p: &str) -> Location {
    match p.rsplit_once(':').and_then(|(p, l)| Some((p, l.parse().ok()?))) { Some((p, l)) => Location::of(p, l), None => Location::of(p, 0) }
}
