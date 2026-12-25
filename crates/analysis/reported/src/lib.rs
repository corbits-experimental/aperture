//! What other tools found, read from the SARIF files that they write. A
//! linter, a type checker or a security scanner so takes part in reviews and
//! in every other report made of findings.

use aperture_model::*;
use aperture_module_api::*;
use serde_json::Value;
use std::collections::BTreeSet;

pub struct Reported;
impl Analysis for Reported {
    fn applies(&self, c: &toml_value::Config) -> bool { !c.reports.is_empty() }
    fn manifest(&self) -> Manifest {
        Manifest::new("reported", "What did other tools find, by the SARIF files listed as `reports` in aperture.toml?").group("search").words("SARIF,ESLint,CodeQL,semgrep,other tools").param("file", "another SARIF file of the project", "").param("path", "directory or glob", "").param("limit", "rows", 200u64).part_of("problems")
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (file, ok) = (cx.params.str("file"), cx.within(cx.params.str("path"))?);
        let files: Vec<&str> = if file.is_empty() { cx.config.reports.iter().map(String::as_str).collect() } else { vec![file] };
        if files.is_empty() { return Err(Error::invalid("give a `file`, or list `reports = [\"…\"]` in aperture.toml")); }
        let known: BTreeSet<String> = cx.files.paths().into_iter().collect();
        let mut items = vec![];
        for f in files {
            let text = cx.files.source(f).ok_or_else(|| Error::not_found(format!("the report {f}; run the tool that writes it")))?;
            items.extend(read(&text, &known).map_err(|e| Error::invalid(format!("{f}: {e}")))?);
        }
        items.retain(|i| ok(&i.at.path));
        Ok(Report::findings("Found by other tools", items, cx.params.usize("limit")))
    }
}

/// The findings of a SARIF 2.1 file. `known` are the paths of the project,
/// for tools that write where a file is on the disk.
pub fn read(text: &str, known: &BTreeSet<String>) -> Result<Vec<Finding>> {
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| Error::invalid(e.to_string()))?;
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let Some(runs) = v["runs"].as_array() else { return Err(Error::invalid("this is no SARIF: it has no `runs`")) };
    let mut out = vec![];
    for run in runs {
        let driver = &run["tool"]["driver"];
        let tool = driver["name"].as_str().unwrap_or("tool").to_lowercase().replace(' ', "-");
        let rules = list(&driver["rules"]);
        let place = |l: &Value| {
            let p = &l["physicalLocation"];
            let a = &p["artifactLocation"];
            let uri = a["uri"].as_str().or_else(|| run["artifacts"][a["index"].as_u64()? as usize]["location"]["uri"].as_str())?;
            let base = a["uriBaseId"].as_str().and_then(|b| run["originalUriBaseIds"][b]["uri"].as_str()).unwrap_or("");
            Some(Location::of(path(uri, base, known), p["region"]["startLine"].as_u64().unwrap_or(0) as u32))
        };
        for r in list(&run["results"]) {
            // Only what is wrong, still there and not waved through.
            let waved = list(&r["suppressions"]).iter().any(|s| matches!(s["status"].as_str(), None | Some("accepted")));
            if waved || r["baselineState"] == "absent" || r["kind"].as_str().is_some_and(|k| k != "fail") { continue; }
            let index = r["ruleIndex"].as_u64().or(r["rule"]["index"].as_u64()).map(|i| i as usize);
            let id = r["ruleId"].as_str().or(r["rule"]["id"].as_str()).or_else(|| rules.get(index?)?["id"].as_str()).unwrap_or("finding");
            let rule = index.and_then(|i| rules.get(i)).filter(|x| x["id"] == id).or_else(|| rules.iter().find(|x| x["id"] == id)).unwrap_or(&Value::Null);
            let level = r["level"].as_str().or(rule["defaultConfiguration"]["level"].as_str());
            let severity = match level { Some("error") => Severity::Error, Some("note") => Severity::Note, Some("none") => continue, _ => Severity::Warning };
            let message = r["message"]["text"].as_str().map(str::to_string).or_else(|| {
                let t = rule["messageStrings"][r["message"]["id"].as_str()?]["text"].as_str()?;
                Some(list(&r["message"]["arguments"]).iter().enumerate().fold(t.to_string(), |t, (i, a)| t.replace(&format!("{{{i}}}"), a.as_str().unwrap_or(""))))
            }).or_else(|| Some(rule["shortDescription"]["text"].as_str()?.to_string())).unwrap_or_default();
            let at = place(&r["locations"][0]).unwrap_or_default();
            let mark = ["fingerprints", "partialFingerprints"].iter().find_map(|k| r[*k].as_object()?.values().next()?.as_str()).map_or_else(|| message.clone(), str::to_string);
            let trail = list(&r["codeFlows"][0]["threadFlows"][0]["locations"]).iter().filter_map(|s| Some(Step { at: place(&s["location"])?, says: s["location"]["message"]["text"].as_str().unwrap_or("").into() })).collect();
            let hash = format!("{:016x}", stable_hash_parts(&[&tool, id, &at.path, &mark]));
            out.push(Finding { trail, ..Finding::new(format!("{tool}/{id}"), severity, at, message.trim(), hash) });
        }
    }
    Ok(out)
}

/// The path in the project that a URI stands for.
fn path(uri: &str, base: &str, known: &BTreeSet<String>) -> String {
    let full = if uri.contains("://") || uri.starts_with('/') { uri.to_string() } else { format!("{base}{uri}") };
    let mut bytes = Vec::with_capacity(full.len());
    let mut rest = full.as_bytes();
    while let [b, tail @ ..] = rest {
        let code = (*b == b'%').then(|| tail.get(..2).and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok())).flatten();
        bytes.push(code.unwrap_or(*b));
        rest = if code.is_some() { &tail[2..] } else { tail };
    }
    let p = String::from_utf8_lossy(&bytes).replace('\\', "/");
    let parts: Vec<&str> = p.strip_prefix("file://").unwrap_or(&p).split('/').filter(|s| !s.is_empty() && *s != ".").collect();
    // The longest end that is a file of the project.
    (0..parts.len()).map(|i| parts[i..].join("/")).find(|p| known.contains(p)).unwrap_or_else(|| parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_tools_write_is_read() {
        let known = BTreeSet::from(["src/a b.ts".to_string(), "b.ts".into()]);
        let v = read(r##"{ "version": "2.1.0", "runs": [{ "tool": { "driver": { "name": "Some Lint", "rules": [
            { "id": "eval", "defaultConfiguration": { "level": "error" }, "messageStrings": { "m": { "text": "no {0} here" } } }, { "id": "quiet" }] } },
            "originalUriBaseIds": { "SRC": { "uri": "file:///home/x/project/" } }, "artifacts": [{ "location": { "uri": "b.ts" } }],
            "results": [
              { "ruleId": "eval", "message": { "id": "m", "arguments": ["eval"] }, "locations": [{ "physicalLocation": { "artifactLocation": { "uri": "src/a%20b.ts", "uriBaseId": "SRC" }, "region": { "startLine": 3 } } }] },
              { "ruleIndex": 1, "message": { "text": "x" }, "locations": [{ "physicalLocation": { "artifactLocation": { "index": 0 } } }],
                "codeFlows": [{ "threadFlows": [{ "locations": [{ "location": { "message": { "text": "from" }, "physicalLocation": { "artifactLocation": { "uri": "/elsewhere/b.ts" }, "region": { "startLine": 1 } } } }] }] }] },
              { "ruleId": "eval", "message": { "text": "waved" }, "suppressions": [{ "kind": "inSource" }] },
              { "ruleId": "eval", "message": { "text": "passed" }, "kind": "pass" }] }] }"##, &known).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].rule.as_str(), v[0].severity, v[0].message.as_str(), &v[0].at), ("some-lint/eval", Severity::Error, "no eval here", &Location::of("src/a b.ts", 3)));
        assert_eq!((v[1].rule.as_str(), v[1].severity, &v[1].at), ("some-lint/quiet", Severity::Warning, &Location::of("b.ts", 0)));
        assert_eq!(v[1].trail, [Step { at: Location::of("b.ts", 1), says: "from".into() }]);
        assert!(read("{}", &known).is_err() && read("no", &known).is_err());
    }
}
