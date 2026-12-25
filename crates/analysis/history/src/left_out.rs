//! Files that usually change together with those of a change, but did not.

use super::likely_share;
use aperture_model::*;
use aperture_module_api::*;
use aperture_store_api::*;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub struct LeftOut;
impl Analysis for LeftOut {
    fn manifest(&self) -> Manifest { Manifest::new("left-out", "Which files usually change together with these, but did not this time?").group("change").words("forgotten file,usually changed together").of_change().param("commits", "history to look at", 1000u64).param("limit", "rows", 200u64).part_of("review") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (c, g) = (cx.change()?, cx.graph()?);
        let past = cx.past(&c.from, cx.params.usize("commits"))?;
        let (log, ch) = (&past.log, &past.files);
        let paths: BTreeSet<&str> = c.all.files.iter().flat_map(|f| [Some(f.path.as_str()), f.old_path.as_deref()]).flatten().collect();
        let live: BTreeMap<&str, Node<'_>> = g.files().map(|(_, n)| (n.path(), n)).collect();
        let small = |i: &&usize| log[**i].changes.len() <= 30;
        let mut left: BTreeMap<&str, (f64, &str, u32, u32)> = BTreeMap::new();
        for p in c.all.files.iter().filter(|f| f.kind != ChangeKind::Deleted).map(|f| f.old_path.as_deref().unwrap_or(&f.path)) {
            let Some(mine) = ch.get(p) else { continue };
            let mine: BTreeSet<usize> = mine.iter().filter(small).copied().collect();
            for (q, v) in ch.iter().filter(|(q, _)| !paths.contains(q.as_str()) && live.contains_key(q.as_str())) {
                let both = v.iter().filter(|i| mine.contains(i)).count() as u32;
                // How often q came along when p changed.
                if both < 3 { continue; }
                let share = likely_share(both, mine.len() as u32);
                if share >= 0.4 && left.get(q.as_str()).is_none_or(|l| l.0 < share) { left.insert(q, (share, p, both, mine.len() as u32)); }
            }
        }
        let items = left.into_iter().map(|(q, (s, p, k, n))| RankItem { label: q.into(), value: thousandths(s), at: location(&live[q]), extra: [("because".to_string(), json!(format!("changed in {k} of the {n} commits that changed {p}")))].into_iter().collect() });
        let r = Report::ranking("Usually changed together, but not this time", "likely share", items, cx.params.usize("limit"));
        Ok(if cx.nested { r } else { r.note(format!("For {}.", c.title)) })
    }
}
