//! Snapshot the inputs of a trusted external producer. A producer that reads
//! other state may supply an opaque revision and must compute at that revision.
use super::*;
impl External {
    pub(super) fn prepare(
        &self,
        cx: &AnalysisContext,
        cache: &PredicateCache,
        req: &mut Value,
    ) -> Result<()> {
        let mut files = serde_json::Map::new();
        let mut remaining = cx.config.limits.share(2).min(16 << 20);
        for name in &cache.files {
            cx.progress.check()?;
            let path = self.root.join(name);
            let contents = match path.canonicalize() {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Value::Null,
                Err(e) => return Err(fail(&self.spec, e)),
                Ok(p) => {
                    if !p.starts_with(&self.root) || !p.is_file() {
                        return Err(fail(&self.spec, format!("invalid predicate input {name}")));
                    }
                    use std::io::Read;
                    let mut text = String::new();
                    std::fs::File::open(p)
                        .and_then(|f| f.take(remaining as u64 + 1).read_to_string(&mut text))
                        .map_err(|e| fail(&self.spec, e))?;
                    remaining = remaining
                        .checked_sub(text.len())
                        .ok_or_else(|| fail(&self.spec, "predicate input budget exceeded"))?;
                    Value::String(text)
                }
            };
            files.insert(name.clone(), contents);
        }
        req["inputs"] = Value::Object(files);
        if cache.revision {
            req["op"] = json!("predicate_revision");
            let response = call(&self.root, &self.spec, req, cx.progress)?;
            let token = response["revision"]
                .as_str()
                .filter(|s| !s.trim().is_empty() && s.len() <= 4096)
                .ok_or_else(|| {
                    fail(
                        &self.spec,
                        "expected a nonempty predicate revision (up to 4096 bytes)",
                    )
                })?;
            req["op"] = json!("predicate");
            req["revision"] = json!(token);
        }
        Ok(())
    }
}
