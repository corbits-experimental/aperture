//! Which lines ran while the tests did, from the lcov reports that test
//! runners write. What nobody measured is unknown, and so is a file that
//! changed since: neither is the same as a line that did not run.

use crate::foreign;
use aperture_model::*;
use aperture_module_api::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Lines that could run, and how often each did.
type Hits = BTreeMap<u32, u64>;
#[derive(Default)]
pub struct Coverage {
    files: BTreeMap<String, Hits>,
    /// Measured, but written after the report.
    pub stale: BTreeSet<String>,
    /// Reports that are named and not there.
    pub missing: Vec<String>,
    /// How many files the reports name that are not in this project.
    pub strange: usize,
}
/// What ran of some lines.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ran {
    pub lines: usize,
    pub ran: usize,
    /// Runs of lines of which none that could run did.
    pub missed: Vec<(u32, u32)>,
}
impl Ran {
    pub fn share(&self) -> f64 { self.ran as f64 / self.lines.max(1) as f64 }
    pub fn percent(&self) -> i64 { (self.share() * 100.0).floor() as i64 }
    /// `31–35, 40`, or the beginning of it.
    pub fn missing(&self) -> String {
        let v: Vec<String> = self.missed.iter().take(5).map(|(a, b)| if a == b { a.to_string() } else { format!("{a}–{b}") }).collect();
        v.join(", ") + if self.missed.len() > 5 { ", …" } else { "" }
    }
}
impl Coverage {
    /// Of these lines of a file. `None`: nobody knows.
    pub fn of(&self, path: &str, from: u32, to: u32) -> Option<Ran> {
        let mut out = Ran::default();
        let mut open = false;
        for (l, n) in self.files.get(path)?.range(from..=to.max(from)) {
            out.lines += 1;
            if *n > 0 { out.ran += 1; open = false; continue; }
            match out.missed.last_mut().filter(|_| open) { Some(m) => m.1 = *l, None => out.missed.push((*l, *l)) }
            open = true;
        }
        (out.lines > 0).then_some(out)
    }
    pub fn node(&self, n: &Node<'_>) -> Option<Ran> { if n.kind == NodeKind::File { self.of(n.path(), 0, u32::MAX) } else { self.of(n.path(), n.line, n.end_line) } }
    pub fn files(&self) -> usize { self.files.len() }
    /// What has to be known to believe a number, or the lack of one.
    pub fn notes(&self) -> Vec<String> {
        let mut v = vec![];
        if !self.missing.is_empty() { v.push(format!("No coverage report at {}: run the tests with coverage first.", self.missing.join(", "))); }
        if let Some(f) = self.stale.first() { v.push(format!("{} files changed after they were measured, such as {f}: their coverage is unknown until the tests run again.", self.stale.len())); }
        if self.strange > 0 { v.push(format!("The reports name {} files that are not in this project.", self.strange)); }
        v
    }
}
/// By how likely a function is to break when it is changed: complicated and
/// not run. (Savoia and Evans, 2007.)
pub fn crap(complexity: f64, share: f64) -> f64 { complexity * complexity * (1.0 - share).powi(3) + complexity }

/// The reports that `coverage` in the configuration names, put together: a
/// line ran if it did in any of them.
pub fn coverage(cx: &AnalysisContext) -> Result<Arc<Coverage>> {
    if cx.config.coverage.is_empty() { return Err(Error::invalid("nothing says where coverage is measured; add the report that your tests write to aperture.toml, for example `coverage = [\"coverage/lcov.info\"]`")); }
    let found: Vec<(&String, Option<(Vec<u8>, std::time::SystemTime)>)> = cx.config.coverage.iter().map(|p| (p, cx.files.beside(p))).collect();
    // A new run of the tests replaces it, though no file of the project changed.
    let key = found.iter().map(|(p, f)| format!("{p} {:?}", f.as_ref().map(|(b, t)| (stable_hash(b), *t)))).collect::<Vec<_>>().join(" ");
    cx.kept(&format!("coverage {key}"), || {
        let mut out = Coverage::default();
        let all: BTreeSet<String> = cx.files.paths().into_iter().collect();
        for (at, f) in &found {
            let Some((bytes, when)) = f else { out.missing.push(at.to_string()); continue };
            let (names, lines): (Vec<String>, Vec<Hits>) = read(&String::from_utf8_lossy(bytes)).into_iter().unzip();
            for (hits, path) in lines.into_iter().zip(foreign::files(&names, at, cx.files.root(), &all)) {
                let Some(path) = path else { out.strange += 1; continue };
                // To the second: some tools write the time no finer.
                if cx.files.written(&path).is_none_or(|w| w > *when + std::time::Duration::from_secs(1)) { out.stale.insert(path); continue; }
                let e = out.files.entry(path).or_default();
                for (l, n) in hits { *e.entry(l).or_default() += n; }
            }
        }
        // Measured anew by another report.
        out.stale.retain(|p| !out.files.contains_key(p));
        Ok(out)
    })
}
/// Files and their lines in an lcov report.
fn read(text: &str) -> Vec<(String, Hits)> {
    let mut out: Vec<(String, Hits)> = vec![];
    for l in text.lines() {
        if let Some(p) = l.strip_prefix("SF:") { out.push((p.trim().to_string(), Hits::new())); }
        else if let Some((_, h)) = out.last_mut() && let Some(d) = l.strip_prefix("DA:") {
            let mut d = d.split(',');
            if let (Some(Ok(line)), Some(Ok(n))) = (d.next().map(str::parse), d.next().map(|n| n.trim().parse::<f64>())) { *h.entry(line).or_default() += n.max(0.0) as u64; }
        }
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lines_and_names() {
        let v = read("TN:\nSF:src/a.ts\nFN:1,f\nDA:1,2\nDA:2,0\nDA:3,0\nDA:5,1\nDA:7,0,x9\nend_of_record\nSF:C:\\p\\b.ts\nDA:1,0\nend_of_record\n");
        assert_eq!((v[0].1.len(), v[1].0.as_str()), (5, "C:\\p\\b.ts"));
        let c = Coverage { files: [("a".to_string(), v[0].1.clone())].into(), ..Default::default() };
        assert_eq!(c.of("a", 1, 7), Some(Ran { lines: 5, ran: 2, missed: vec![(2, 3), (7, 7)] }));
        assert_eq!((c.of("a", 4, 4), c.of("b", 1, 9)), (None, None));
        assert_eq!((crap(5.0, 1.0), crap(5.0, 0.0)), (5.0, 30.0));
    }
}
