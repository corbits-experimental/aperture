//! The history window can move without changing the sequence of partners
//! for most files. Keep one bounded set of per-file contributions per engine.
//! No commit offsets or graph indices survive an update.
use super::*;
use std::sync::{Arc, Mutex};

struct Contributions {
    membership: Vec<BlobId>,
    // Partner, occurrences, first occurrence within this owner's timeline.
    pairs: Vec<(String, u32, usize)>,
}
type Previous = BTreeMap<String, Arc<Contributions>>;

pub(super) fn co_changes<'a>(
    cx: &AnalysisContext,
    (per, linked): &HistoryInputs<'a>,
) -> Result<CoChanges<'a>> {
    let mut timelines = BTreeMap::<&str, Vec<(usize, usize)>>::new();
    let mut revisions = Vec::with_capacity(per.len());
    for (commit, paths) in per.iter().enumerate() {
        cx.progress.check()?;
        revisions.push(BlobId::of(
            &serde_json::to_vec(paths).map_err(|e| Error::invalid(e.to_string()))?,
        ));
        for (pos, &path) in paths.iter().enumerate() {
            timelines.entry(path).or_default().push((commit, pos));
        }
    }
    let cache = cx.kept_by_content::<Mutex<Arc<Previous>>>("co-change contributions v1")?;
    let prior = cache.lock().unwrap().clone();
    let mut next = Previous::new();
    let mut budget = cx.config.limits.share(3);
    let mut rows = vec![];
    let min = cx.params.usize("min_together");
    let hidden = cx.params.bool("hidden");
    for (&a, at) in &timelines {
        cx.progress.check()?;
        let membership: Vec<_> = at.iter().map(|&(commit, _)| revisions[commit]).collect();
        let contribution = if let Some(c) = prior.get(a).filter(|c| c.membership == membership) {
            c.clone()
        } else {
            let mut counts = BTreeMap::new();
            for (ordinal, &(commit, pos)) in at.iter().enumerate() {
                for &b in &per[commit][pos + 1..] {
                    counts.entry(b).or_insert((0u32, ordinal)).0 += 1;
                }
            }
            Arc::new(Contributions {
                membership,
                pairs: counts
                    .into_iter()
                    .map(|(b, (n, first))| (b.to_owned(), n, first))
                    .collect(),
            })
        };
        let mut size = 128 + a.len() + at.len() * 20;
        for (b, n, first) in &contribution.pairs {
            size += 48 + b.len();
            let (&b, other) = timelines
                .get_key_value(b.as_str())
                .ok_or_else(|| Error::invalid("missing co-change partner"))?;
            if (*n as usize) < min || hidden && linked.contains(&(a, b)) {
                continue;
            }
            let union = at.len() + other.len() - *n as usize;
            rows.push(((a, b), *n, likely_share(*n, union as u32), at[*first].0));
        }
        if let Some(left) = budget.checked_sub(size) {
            budget = left;
            next.insert(a.to_string(), contribution);
        }
    }
    cx.progress.check()?;
    *cache.lock().unwrap() = Arc::new(next);
    Ok(rows)
}
