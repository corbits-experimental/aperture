//! Code of the same shape, whatever its names.

use aperture_core::copies::{ALIKE, LEAST, forms, groups};
use aperture_model::*;
use aperture_module_api::*;
use rayon::prelude::*;
use rustc_hash::FxHashMap;

fn grams(t: &[(Span, u64)], n: usize) -> Vec<u64> {
    t.windows(n).map(|w| { let mut h = StableHasher::default(); w.iter().for_each(|x| h.write_u64(x.1)); h.finish() }).collect()
}
/// Share of query grams (with multiplicity) in the best window of the text.
pub fn best_window(q: &[u64], text: &[u64]) -> Option<(f64, usize, usize)> {
    if q.is_empty() || text.is_empty() { return None; }
    let mut want: FxHashMap<u64, i32> = FxHashMap::default();
    for g in q { *want.entry(*g).or_default() += 1; }
    // Some slack, so an inserted line does not cut off the match.
    let len = q.len() + q.len() / 4;
    let (mut have, mut best) = (0i32, (0i32, 0usize));
    for i in 0..text.len() {
        if let Some(w) = want.get_mut(&text[i]) { if *w > 0 { have += 1; } *w -= 1; }
        if i >= len && let Some(w) = want.get_mut(&text[i - len]) { *w += 1; if *w > 0 { have -= 1; } }
        if have > best.0 { best = (have, i); }
    }
    (best.0 > 0).then(|| (best.0 as f64 / q.len() as f64, (best.1 + 1).saturating_sub(len), best.1))
}

pub struct Similar;
impl Analysis for Similar {
    fn manifest(&self) -> Manifest {
        Manifest::new("similar", "Where else does code of this shape exist? Names and literals are ignored.").group("search").words("same shape,near duplicate of this snippet")
            .param("snippet", "code to look for", "").param("language", "typescript, tsx, javascript, rust, python or go; needed with a snippet", "")
            .param("target", "symbol, instead of a snippet", "").takes(Takes::Symbol).about().param("threshold", "0 to 1: share of the snippet's structure that must match", 0.6)
            .param("path", "directory or glob", "").param("limit", "rows", 20u64)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let g = cx.graph()?;
        let (snippet, target) = (cx.params.str("snippet"), cx.params.str("target"));
        let (hint, text, own) = if !target.is_empty() {
            let n = NodeId::from_hex(target).and_then(|i| g.node(i)).ok_or_else(|| Error::not_found(format!("symbol id `{target}`")))?;
            let s = cx.files.source(n.path()).unwrap_or_default();
            (n.path().to_string(), s.get(n.start as usize..n.end as usize).unwrap_or("").to_string(), Some(n))
        } else {
            let ext = cx.files.extension(cx.params.str("language"))?;
            (format!("snippet.{ext}"), snippet.to_string(), None)
        };
        let qt = cx.files.tokens(&hint, &text);
        if qt.len() < 6 { return Err(Error::invalid("the snippet is too short to have a shape (at least 6 tokens)")); }
        let n = 5.min(qt.len() - 1);
        let q = grams(&qt, n);
        let family = |p: &str| cx.files.language(p).unwrap_or("");
        let (fam, ok, min) = (family(&hint), cx.scope()?, cx.params.f64("threshold").max(0.05));
        let files: Vec<Node<'_>> = g.files().map(|x| x.1).filter(|f| ok(f) && family(f.path()) == fam).collect();
        let mut hits: Vec<(f64, String, Span)> = files.par_iter().flat_map_iter(|f| {
            let src = cx.files.source(f.path()).unwrap_or_default();
            let t = cx.files.tokens(f.path(), &src);
            let tg = grams(&t, n);
            let facts = cx.files.facts(f.path());
            let mut out = Vec::new();
            // Compare per function, so each reports once, then loose code between them.
            let mut spans: Vec<Span> = facts.iter().flat_map(|x| x.defs.iter().filter(|d| d.kind.is_callable()).map(|d| d.span)).collect();
            spans.push(Span { start: 0, end: f.end });
            for s in spans {
                let (a, b) = (t.partition_point(|x| x.0.start < s.start), t.partition_point(|x| x.0.end <= s.end));
                if b < a + n { continue; }
                if let Some((score, i, j)) = best_window(&q, &tg[a..b + 1 - n]).filter(|x| x.0 >= min) {
                    out.push((score, f.path().to_string(), Span { start: t[a + i].0.start, end: t[a + j + n - 1].0.end }));
                }
            }
            out
        }).collect();
        hits.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)).then((a.2.end - a.2.start).cmp(&(b.2.end - b.2.start))).then(a.2.start.cmp(&b.2.start)));
        let mut taken: FxHashMap<String, Vec<Span>> = FxHashMap::default();
        let mut rows: FxHashMap<&str, Vec<Node<'_>>> = FxHashMap::default();
        for (_, s) in g.symbols().filter(|(_, s)| s.sub() != "impl") { rows.entry(s.path()).or_default().push(s); }
        let mut items = Vec::new();
        for (score, path, s) in hits {
            if own.is_some_and(|o| o.path() == path && s.start < o.end && o.start < s.end) { continue; }
            let v = taken.entry(path.clone()).or_default();
            if v.iter().any(|x| x.overlaps(&s)) { continue; }
            v.push(s);
            let Some(facts) = cx.files.facts(&path) else { continue };
            let (line, end) = (facts.line_of(s.start), facts.line_of(s.end.max(1) - 1));
            let within = rows.get(path.as_str()).and_then(|v| v.iter().filter(|n| n.start <= s.start && s.start < n.end).min_by_key(|n| n.end - n.start));
            items.push(RankItem { label: within.map_or_else(|| path.clone(), |n| n.qname().to_string()), value: thousandths(score), at: Location { id: within.map(|n| n.id), path, line }, extra: [("end_line".to_string(), end.into())].into_iter().collect() });
        }
        Ok(Report::ranking("Similar code", "similarity", items, cx.params.usize("limit")))
    }
}

pub struct Clones;
impl Analysis for Clones {
    fn manifest(&self) -> Manifest {
        Manifest::new("clones", "Which functions were copied, exactly or nearly?").group("quality").words("duplicate,duplication,copy paste,copied,repeated code").param("threshold", "estimated similarity from 0 to 1; 1 means identical shape", ALIKE)
            .param("min_tokens", "ignore smaller functions", LEAST as u64).param("path", "directory or glob", "").param("limit", "groups", 30u64)
    }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let (g, ok, min, th) = (cx.graph()?, cx.scope()?, cx.params.usize("min_tokens"), cx.params.f64("threshold"));
        let all = forms(cx, &g, min, ok);
        let items: Vec<RankItem> = groups(cx, &all, th).into_iter().map(|(i, group)| {
            let d = &all[i];
            let hundredths = |x: f64| (x * 100.0).round() / 100.0;
            let least = group.iter().map(|g| g.1).fold(1.0, f64::min);
            let copies: Vec<serde_json::Value> = group.iter().map(|(j, s)| { let n = all[*j].node; serde_json::json!({ "id": n.id, "name": n.qname(), "path": n.path(), "line": n.line, "similarity": hundredths(*s) }) }).collect();
            rank(&d.node, (d.size as usize * group.len()) as f64, [("copies", copies.into()), ("tokens", d.size.into()), ("least_similar", hundredths(least).into())])
        }).collect();
        Ok(Report::ranking("Copied functions", "duplicated tokens", items, cx.params.usize("limit")).note("Similarity below 1 is estimated from 32 hashes, about ±0.1."))
    }
}

pub fn measures() -> Vec<std::sync::Arc<dyn ProjectMeasure>> {
    vec![measure(|_| MeasureInfo::count("copies", "copied functions", Better::Lower), |cx| {
        let g = cx.graph()?;
        let all = forms(cx, &g, LEAST, |n| !cx.tests.symbol(n));
        Ok(Some(groups(cx, &all, ALIKE).iter().map(|x| x.1.len()).sum::<usize>() as f64))
    })]
}

#[cfg(test)]
mod tests {
    use super::best_window;
    #[test]
    fn finds_a_part_of_a_longer_text() {
        let text: Vec<u64> = (0..100).collect();
        let (s, a, b) = best_window(&(40..50).collect::<Vec<_>>(), &text).unwrap();
        assert!(s == 1.0 && a <= 40 && b == 49, "{s} {a} {b}");
        assert_eq!(best_window(&[7, 7], &text).unwrap().0, 0.5, "repeats must repeat");
        assert!(best_window(&[500], &text).is_none());
    }
}
