//! What `package.json` lets others ask for, found in the source.

use super::*;

/// Directories that are built, not written.
const BUILT: [&str; 12] = ["dist", "build", "lib", "out", "output", "esm", "cjs", "types", "es", "module", "umd", "dist-types"];
/// Builds of one thing for several uses stand side by side in these.
const FORMS: [&str; 12] = ["esm", "cjs", "types", "es", "umd", "src", "node", "browser", "import", "require", "mjs", "commonjs"];
const CODE: [&str; 11] = [".d.ts", ".d.mts", ".d.cts", ".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs"];
fn stem(f: &str) -> Option<&str> { CODE.iter().find_map(|e| f.strip_suffix(e)) }

/// Where the source of a published path may be, the likeliest first.
fn sources(e: &str) -> Vec<String> {
    let e = e.trim_start_matches("./");
    let mut out = vec![];
    if let Some((first, rest)) = e.split_once('/') && BUILT.contains(&first) {
        let plain = |x: &str| stem(x).unwrap_or(x).to_string();
        let mut rest = Some(rest);
        // `dist/esm/index.js` is as good as `dist/index.js`.
        while let Some(r) = rest { out.extend([format!("src/{}", plain(r)), plain(r)]); rest = r.split_once('/').filter(|x| FORMS.contains(&x.0)).map(|x| x.1); }
    }
    out.push(e.into());
    out
}
/// A published path as a file of the project.
pub(crate) fn source(p: &dyn ProjectView, dir: &str, e: &str) -> Option<String> { sources(e).iter().find_map(|b| TsResolver::file(p, &join(dir, b)?)) }

/// `./features/*` stands for each file there: what the `*` is, and the file.
fn each(p: &dyn ProjectView, dir: &str, to: &str) -> Vec<(String, String)> {
    let Some((_, after)) = to.split_once('*') else { return vec![] };
    let after = stem(after).unwrap_or(after);
    sources(to).iter().map(|s| {
        let before = s.split('*').next().unwrap_or("");
        let before = if dir.is_empty() { before.to_string() } else { format!("{dir}/{before}") };
        let all = p.paths();
        all[all.partition_point(|f| *f < before)..].iter().take_while(|f| f.starts_with(&before)).filter_map(|f| {
            let star = stem(f)?.get(before.len()..)?.strip_suffix(after)?;
            (!star.is_empty() && !star.contains(".test") && !star.contains(".spec")).then(|| (star.to_string(), f.clone()))
        }).collect::<Vec<_>>()
    }).find(|v| !v.is_empty()).unwrap_or_default()
}

impl TsResolver {
    pub(crate) fn packages(&self, p: &dyn ProjectView) -> Vec<Package> {
        self.manifests.iter().filter_map(|(dir, v)| {
            let name = v["name"].as_str()?.to_string();
            let main = || [&v["source"], &v["types"], &v["typings"], &v["module"], &v["main"]].into_iter().flat_map(leads).collect::<Vec<_>>();
            // Every name, and all that it may lead to.
            let asked: Vec<(String, Vec<&str>)> = match &v["exports"] {
                serde_json::Value::Object(o) if o.keys().any(|k| k.starts_with('.')) => o.iter().map(|(k, v)| (k.trim_start_matches('.').trim_start_matches('/').to_string(), leads(v))).collect(),
                serde_json::Value::Null => Some(main()).filter(|m| !m.is_empty()).map(|m| (String::new(), m)).into_iter().collect(),
                x => vec![(String::new(), leads(x))],
            };
            let (mut entries, mut known): (Vec<Entry>, bool) = (vec![], true);
            for (name, to) in asked {
                // Styles and data have no names to use.
                let to: Vec<&str> = to.into_iter().filter(|t| stem(t).is_some() || t.ends_with('*') || !t.rsplit('/').next().unwrap_or("").contains('.')).collect();
                if to.is_empty() { continue; }
                if let Some((before, after)) = name.split_once('*') {
                    let found = to.iter().map(|t| each(p, dir, t)).find(|v| !v.is_empty()).unwrap_or_default();
                    known &= !found.is_empty();
                    entries.extend(found.into_iter().map(|(star, file)| Entry { name: format!("{before}{star}{after}"), file, all_imports: false }));
                    continue;
                }
                // A browser may be given another file than a server. Types beside
                // the code they are of say the same again.
                let mut files: Vec<String> = to.iter().filter_map(|t| source(p, dir, t)).collect();
                files.sort_by_key(|f| (stem(f).map(str::to_string), !f.contains(".d.")));
                files.dedup_by(|b, a| stem(a) == stem(b));
                known &= !files.is_empty();
                entries.extend(files.into_iter().map(|file| Entry { name: name.clone(), file, all_imports: false }));
            }
            if entries.is_empty() && known {
                // Node looks for this by itself. A program offers nothing.
                match TsResolver::file(p, &join(dir, "index")?) { Some(file) => entries.push(Entry { file, ..Default::default() }), None => known = !v["bin"].is_null() }
            }
            Some(Package { dir: dir.clone(), name, language: "typescript", entries: known.then_some(entries), private: v["private"] == true })
        }).collect()
    }
}
