//! Files that usually change together with those of a change, but did not.

use super::likely_share;
use aperture_model::*;
use aperture_module_api::*;
use aperture_store_api::*;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub struct LeftOut;
impl Analysis for LeftOut {
    fn manifest(&self) -> Manifest {
        let mut m = Manifest::new("left-out", "Which files usually change together with these, but did not this time?").group("change").words("forgotten file,usually changed together").of_change().param("commits", "history to look at", 1000u64)
            .param("share", "how often a file must have come along, 0 to 1; higher gives fewer false alarms", 0.4).param("limit", "rows", 200u64).part_of("review");
        m.details = "A changed file is compared with the commits that changed it before, a new one with those that added a file of its kind to its directory. The share is the lower end of the 95% Wilson interval, so three of three count as 0.44.".into();
        m
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (c, g, least) = (cx.change()?, cx.graph()?, cx.params.f64("share"));
        if !(0.0..=1.0).contains(&least) { return Err(Error::invalid("share must be from 0 to 1")); }
        let past = cx.past(&c.from, cx.params.usize("commits"))?;
        let (log, ch) = (&past.log, &past.files);
        let paths: BTreeSet<&str> = c.all.files.iter().flat_map(|f| [Some(f.path.as_str()), f.old_path.as_deref()]).flatten().collect();
        let live: BTreeMap<&str, Node<'_>> = g.files().map(|(_, n)| (n.path(), n)).collect();
        let small = |i: &usize| log[*i].changes.len() <= 30;
        let adds = |i: usize, f: &dyn Fn(&str) -> bool| log[i].changes.iter().any(|x| x.kind == ChangeKind::Added && f(&x.path));
        // Earlier commits that did the same, and how to say what they did.
        let mut alike: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
        for f in c.all.files.iter().filter(|f| f.kind != ChangeKind::Deleted) {
            let p = f.old_path.as_deref().unwrap_or(&f.path);
            if f.kind != ChangeKind::Added { if let Some(v) = ch.get(p) { alike.insert(format!("changed {p}"), v.iter().copied().filter(small).collect()); } continue; }
            let (dir, kind) = place(p);
            let what = format!("added a {}file to {}", kind.map_or(String::new(), |k| format!(".{k} ")), if dir.is_empty() { "the top directory" } else { dir });
            alike.entry(what).or_insert_with(|| (0..log.len()).filter(small).filter(|i| adds(*i, &|x| place(x) == (dir, kind))).collect());
        }
        let mut left: BTreeMap<&str, (f64, &str, usize, usize)> = BTreeMap::new();
        for (what, mine) in alike.iter().filter(|a| a.1.len() >= 3) {
            for (q, v) in ch.iter().filter(|(q, _)| !paths.contains(q.as_str()) && live.contains_key(q.as_str())) {
                // How often q came along; that it was new itself says nothing.
                let both = v.iter().filter(|i| mine.contains(i)).count();
                if both < 3 { continue; }
                let both = both - v.iter().filter(|i| mine.contains(i) && adds(**i, &|x| x == q)).count();
                if both < 3 { continue; }
                let share = likely_share(both as u32, mine.len() as u32);
                if share >= least && left.get(q.as_str()).is_none_or(|l| l.0 < share) { left.insert(q, (share, what, both, mine.len())); }
            }
        }
        let items = left.into_iter().map(|(q, (s, what, k, n))| RankItem { label: q.into(), value: thousandths(s), at: location(&live[q]), extra: [("because".to_string(), json!(format!("changed in {k} of the {n} commits that {what}")))].into_iter().collect() });
        let r = Report::ranking("Usually changed together, but not this time", "likely share", items, cx.params.usize("limit"));
        Ok(if cx.nested { r } else { r.note(format!("For {}.", c.title)) })
    }
}
/// The directory of a file and its extension.
fn place(path: &str) -> (&str, Option<&str>) { let (dir, name) = path.rsplit_once('/').unwrap_or(("", path)); (dir, name.rsplit_once('.').map(|x| x.1)) }
