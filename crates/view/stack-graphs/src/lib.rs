//! Imports names resolved by `sidecars/stack-graphs`, a separate program
//! because stack-graphs needs an older Tree-sitter than the rest.

use aperture_model::*;
use aperture_module_api::*;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Deserialize)]
struct File { tool: String, documents: Vec<Doc> }
#[derive(Deserialize)]
struct Doc {
    path: String,
    /// Git's id of the content that was resolved.
    blob: String,
    /// Start and end byte, whether this is the definition, and its id.
    names: Vec<(usize, usize, bool, String)>,
}

pub struct StackGraphs;
impl ViewProvider for StackGraphs {
    fn view(&self) -> ViewId { ViewId::StackGraphs }
    fn import(&self, bytes: &[u8], source: &dyn Fn(&str) -> Option<(Arc<str>, BlobId)>) -> Result<ViewImport> {
        let f: File = serde_json::from_slice(bytes).map_err(|e| Error::invalid(format!("not output of aperture-stack-graphs: {e}")))?;
        let mut out = ViewImport::default();
        for d in f.documents {
            let Some((src, blob)) = source(&d.path) else { out.rejected.push((d.path, "not in the project, or changed on disk".into())); continue };
            if blob.to_string() != d.blob { out.rejected.push((d.path, "resolved from different content".into())); continue; }
            let mut facts = IndexedFacts { view: ViewId::StackGraphs, tool: f.tool.clone(), ..Default::default() };
            let mut ids: HashMap<String, u32> = HashMap::new();
            for (a, b, is_definition, id) in d.names {
                if src.get(a..b).is_none_or(str::is_empty) { continue; }
                let moniker = *ids.entry(id).or_insert_with_key(|k| { facts.monikers.push(k.clone()); facts.monikers.len() as u32 - 1 });
                facts.occurrences.push(IndexedOccurrence { moniker, span: Span::new(a, b), is_definition, is_import: false, kind: RefKind::Read });
            }
            out.documents.push(IndexedDocument { path: d.path, blob, facts });
        }
        Ok(out)
    }
}
