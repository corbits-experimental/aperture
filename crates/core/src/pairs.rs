//! Functions as they were before a change and as they are after it.

use aperture_model::*;
use aperture_module_api::*;
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;

/// One file of one version.
pub struct Text { pub path: String, pub src: String, pub facts: Arc<FileFacts>, pub tree: tree_sitter::Tree }
impl Text {
    /// The functions, each with its full name.
    pub fn functions(&self) -> impl Iterator<Item = (u32, String)> + '_ { self.facts.defs.iter().enumerate().filter(|(_, d)| d.kind.is_callable()).map(|(i, _)| (i as u32, self.facts.qualified_name(i))) }
    pub fn def(&self, i: u32) -> &DefFact { &self.facts.defs[i as usize] }
    pub fn text(&self, s: Span) -> &str { s.text(&self.src) }
}
/// A function, by its file and its position among the definitions there.
pub type At = (Arc<Text>, u32);
pub struct Pair { pub old: At, pub new: At }
#[derive(Default)]
pub struct Pairs {
    /// Functions of both versions that are not the same.
    pub changed: Vec<Pair>, pub added: Vec<At>, pub removed: Vec<At>,
    /// Every changed file.
    pub before: BTreeMap<String, Arc<Text>>, pub after: BTreeMap<String, Arc<Text>>,
}
/// For the change that the parameters name. Tests are left out.
pub fn pairs(cx: &AnalysisContext) -> Result<Arc<Pairs>> {
    cx.shared(&format!("pairs {:?}", (cx.params.str("from"), cx.params.str("to"))), || {
        let c = cx.change()?;
        let files: Vec<_> = c.all.files.iter().filter(|f| cx.files.language(&f.path).is_some() && !cx.tests.file(&f.path)).collect();
        let vcs = cx.repository()?;
        // Texts by where they are kept, or as they are on disk.
        let read = |list: Vec<(String, Option<BlobId>)>| -> Result<BTreeMap<String, Arc<Text>>> {
            let ids: Vec<BlobId> = list.iter().filter_map(|x| x.1).collect();
            let mut texts = vcs.blobs(&ids)?.into_iter();
            let known: Vec<(String, Option<Vec<u8>>, Option<BlobId>)> = list.into_iter().map(|(p, b)| { let t = b.and_then(|_| texts.next().flatten()); (p, t, b) }).collect();
            Ok(known.into_par_iter().filter_map(|(p, t, b)| {
                let (src, facts) = match (t, b) { (Some(t), Some(b)) => (String::from_utf8(t).ok()?, cx.files.historical(&p, &[b]).ok()?.pop()??), _ => (cx.files.source(&p)?, cx.files.facts(&p)?) };
                if facts.generated { return None; }
                let tree = cx.files.parse(&p, &src)?;
                Some((p.clone(), Arc::new(Text { path: p, src, facts, tree })))
            }).collect())
        };
        let before = read(files.iter().filter_map(|f| Some((f.old_path.clone().unwrap_or_else(|| f.path.clone()), Some(f.old_blob?)))).collect())?;
        let after = read(files.iter().filter(|f| f.kind != aperture_store_api::ChangeKind::Deleted).map(|f| (f.path.clone(), c.to.as_ref().and(f.new_blob))).collect())?;
        let index = |m: &BTreeMap<String, Arc<Text>>| -> BTreeMap<(String, String), Vec<At>> { let mut out: BTreeMap<_, Vec<At>> = BTreeMap::new(); for t in m.values() { for (i, q) in t.functions() { out.entry((t.path.clone(), q)).or_default().push((t.clone(), i)); } } out };
        let (olds, news) = (index(&before), index(&after));
        let mut p = Pairs::default();
        for s in &c.all.symbols {
            let (was, is) = ((s.old_path.as_ref().unwrap_or(&s.path).clone(), s.old_name.as_ref().unwrap_or(&s.name).clone()), (s.path.clone(), s.name.clone()));
            // Several of one name cannot be told apart.
            let one = |m: &BTreeMap<_, Vec<At>>, k: &(String, String)| m.get(k).filter(|v| v.len() == 1).map(|v| v[0].clone());
            match s.change.as_str() {
                "added" => p.added.extend(one(&news, &is)),
                "removed" => p.removed.extend(one(&olds, &was)),
                "modified" | "signature" => if let (Some(old), Some(new)) = (one(&olds, &was), one(&news, &is)) { p.changed.push(Pair { old, new }); },
                _ => {}
            }
        }
        (p.before, p.after) = (before, after);
        Ok(p)
    })
}
