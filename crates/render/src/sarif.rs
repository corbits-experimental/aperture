//! Findings as other tools, editors and code hosts read them.

use aperture_model::*;
use aperture_module_api::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub struct Sarif;
impl Renderer for Sarif {
    fn id(&self) -> &'static str { "sarif" }
    fn supports(&self, s: &Shape) -> bool { matches!(s, Shape::Findings { .. } | Shape::Sections { .. }) }
    fn render(&self, r: &Report) -> Result<String> {
        /// Each finding with the report it is from.
        fn all<'a>(r: &'a Report, out: &mut Vec<(&'a str, &'a Finding)>, notes: &mut Vec<&'a str>) {
            notes.extend(r.notes.iter().map(String::as_str));
            match &r.shape { Shape::Findings { items } => out.extend(items.iter().map(|f| (r.title.as_str(), f))), Shape::Sections { sections } => for s in sections { all(s, out, notes) }, _ => {} }
        }
        let (mut items, mut notes) = (vec![], vec![]);
        all(r, &mut items, &mut notes);
        let mut rules: BTreeMap<&str, &str> = BTreeMap::new();
        for (title, f) in items.iter().filter(|f| f.1.rule != FAILED) { rules.entry(&f.rule).or_insert(title); }
        let index: BTreeMap<&str, usize> = rules.keys().enumerate().map(|(i, r)| (*r, i)).collect();
        // A check that could not run found nothing; that is said elsewhere.
        type Of<'a> = Vec<&'a (&'a str, &'a Finding)>;
        let (failed, found): (Of, Of) = items.iter().partition(|f| f.1.rule == FAILED);
        let says = failed.iter().map(|f| json!({ "level": "error", "message": { "text": f.1.message } })).chain(notes.iter().map(|n| json!({ "level": "note", "message": { "text": n } })));
        let v = json!({
            "$schema": "https://json.schemastore.org/sarif-2.1.0.json", "version": "2.1.0",
            "runs": [{
                "tool": { "driver": {
                    "name": "aperture", "semanticVersion": env!("CARGO_PKG_VERSION"),
                    "rules": rules.iter().map(|(id, title)| {
                        let short = words(id);
                        json!({ "id": id, "name": id, "shortDescription": { "text": short }, "fullDescription": { "text": format!("{short}: found by the check \"{title}\"") }, "help": { "text": format!("Run `aperture analyze` to see the checks; this one is \"{title}\".") } })
                    }).collect::<Vec<_>>(),
                } },
                "originalUriBaseIds": { "SRCROOT": { "description": { "text": "The root of the project" } } },
                "columnKind": "unicodeCodePoints",
                "invocations": [{ "executionSuccessful": failed.is_empty(), "toolExecutionNotifications": says.collect::<Vec<_>>() }],
                "results": found.iter().map(|(_, f)| result(f, index[f.rule.as_str()])).collect::<Vec<_>>(),
            }]
        });
        serde_json::to_string_pretty(&v).map_err(|e| Error::backend("sarif", e))
    }
}

fn result(f: &Finding, rule: usize) -> Value {
    let mut v = json!({ "ruleId": f.rule, "ruleIndex": rule, "level": f.severity, "message": { "text": f.message }, "locations": [place(&f.at)] });
    // The first is what GitHub follows a finding by, through moved lines.
    if !f.fingerprint.is_empty() { v["partialFingerprints"] = json!({ "primaryLocationLineHash": f.fingerprint, "aperture/v1": f.fingerprint }); }
    if !f.trail.is_empty() {
        let steps: Vec<Value> = f.trail.iter().map(|s| { let mut l = place(&s.at); l["message"] = json!({ "text": s.says }); json!({ "location": l }) }).collect();
        v["codeFlows"] = json!([{ "threadFlows": [{ "locations": steps }] }]);
    }
    v
}
fn place(l: &Location) -> Value {
    // An address may hold only some characters.
    let uri: String = l.path.bytes().map(|b| if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    json!({ "physicalLocation": { "artifactLocation": { "uri": uri, "uriBaseId": "SRCROOT" }, "region": { "startLine": l.line.max(1) } } })
}
/// `no-unwrap` as words.
fn words(id: &str) -> String {
    let t = id.replace(['-', '_'], " ");
    let mut c = t.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}
