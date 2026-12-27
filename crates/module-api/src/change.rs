//! History and the change under review, as analyses and signals see them.

use crate::*;
use aperture_store_api::*;
use std::collections::{BTreeMap, HashMap};

/// Commits before and including `rev`, newest first.
pub struct Past { pub rev: String, pub commits: usize, pub log: Vec<CommitChanges>,
    /// Does this commit say that it repairs something?
    pub fix: Vec<bool>,
    /// The commits that changed each file, by its present path.
    pub files: BTreeMap<String, Vec<usize>> }

const FIX: &[&str] = &["fix", "fixes", "fixed", "fixing", "bug", "bugs", "bugfix", "hotfix", "regression", "crash", "crashes", "defect"];
const NOT_FIX: &[&str] = &["typo", "typos", "lint", "lints", "clippy", "fmt", "formatting", "docs", "doc", "comment", "comments", "readme", "changelog"];
/// Does the message say that this commit repairs behaviour?
pub fn is_fix(c: &toml_value::History, summary: &str) -> bool {
    let has = |own: &Option<Vec<String>>, usual: &[&str], w: &str| match own { Some(l) => l.iter().any(|x| x.eq_ignore_ascii_case(w)), None => usual.contains(&w) };
    let low = summary.to_lowercase();
    let words = || low.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    words().any(|w| has(&c.fix_words, FIX, w)) && !words().any(|w| has(&c.not_fix_words, NOT_FIX, w))
}
/// Changes per current path, following renames backwards.
pub fn churn(log: &[CommitChanges]) -> BTreeMap<String, Vec<usize>> {
    let mut now: BTreeMap<String, String> = BTreeMap::new(); // old name → current name
    let mut out: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, c) in log.iter().enumerate() {
        let mut renames = vec![];
        for x in &c.changes {
            let cur = now.get(&x.path).cloned().unwrap_or_else(|| x.path.clone());
            out.entry(cur.clone()).or_default().push(i);
            if let Some(o) = &x.old_path { renames.push((x.path.clone(), o.clone(), cur)); }
        }
        for (new, _, _) in &renames { now.remove(new); }
        for (_, old, cur) in renames { now.insert(old, cur); }
    }
    out
}
impl Past {
    /// The commits that changed a file, newest first, each with that change.
    pub fn touches(&self, path: &str) -> Vec<(usize, &FileChange)> {
        let mut then = path;
        self.files.get(path).into_iter().flatten().filter_map(|i| {
            let c = self.log[*i].changes.iter().find(|c| c.path == then)?;
            if let Some(o) = &c.old_path { then = o; }
            Some((*i, c))
        }).collect()
    }
}

/// Lines of the newer side that changed, by path.
pub type Lines = BTreeMap<String, Vec<(u32, u32)>>;
/// The change under review: between two revisions, or up to the files as they
/// are now.
pub struct Change { pub title: String, pub all: Changes, pub lines: Lines, pub from: String,
    /// `None` for the files as they are now.
    pub to: Option<String>, pub sizes: Vec<LineCount>, pub commit: Option<Commit> }
impl Change {
    /// Is this finding on a line that the change wrote?
    pub fn touches(&self, at: &Location) -> bool { self.lines.get(&at.path).is_some_and(|l| l.iter().any(|(a, b)| (*a..=*b).contains(&at.line))) }
}

/// One change as a [`ChangeSignal`] sees it, from the past or under review.
pub struct Candidate<'a> {
    /// The commit, or `change` for the one under review.
    pub id: &'a str,
    /// Unknown for uncommitted work.
    pub commit: Option<&'a Commit>, pub fix: bool, pub files: &'a [FileChange], pub sizes: &'a [LineCount] }
pub const UNDER_REVIEW: &str = "change";
/// Past commits, and the change under review if there is one.
pub struct Candidates { pub past: Arc<Past>, pub sizes: Arc<Vec<Vec<LineCount>>>, pub change: Option<Arc<Change>> }
impl Candidates {
    /// Oldest first; the change under review comes last.
    pub fn list(&self) -> Vec<Candidate<'_>> {
        let mut v: Vec<Candidate> = self.past.log.iter().zip(self.sizes.iter()).zip(&self.past.fix).rev().map(|((c, s), f)| Candidate { id: &c.commit.id, commit: Some(&c.commit), fix: *f, files: &c.changes, sizes: s }).collect();
        v.extend(self.change.iter().map(|c| Candidate { id: UNDER_REVIEW, commit: c.commit.as_ref(), fix: false, files: &c.all.files, sizes: &c.sizes }));
        v
    }
}
/// For each change, the average over its files of something remembered about
/// each file from earlier changes only.
pub fn remembered<T: Default>(list: &[Candidate], read: impl Fn(&T, &Candidate) -> f64, learn: impl Fn(&mut T, &Candidate)) -> Vec<f64> {
    let mut known: HashMap<&str, T> = HashMap::new();
    list.iter().map(|c| {
        for x in c.files { if let Some(o) = &x.old_path && let Some(v) = known.remove(o.as_str()) { known.insert(&x.path, v); } }
        let sum: f64 = c.sizes.iter().filter_map(|l| known.get(l.path.as_str())).map(|t| read(t, c)).sum();
        for l in c.sizes { learn(known.entry(&l.path).or_default(), c); }
        sum / c.sizes.len().max(1) as f64
    }).collect()
}

impl Manifest {
    /// Takes the change under review; see [`AnalysisContext::change`].
    pub fn of_change(self) -> Self {
        self.history().param("from", "revision to compare with, such as main; empty for uncommitted changes or, without any, the last commit", "").param("to", "revision; empty for the files as they are now", "")
    }
    pub fn takes_change(&self) -> bool { self.params.iter().any(|p| p.name == "from") }
}
impl AnalysisContext<'_> {
    pub fn repository(&self) -> Result<&dyn Vcs> { self.vcs.ok_or_else(|| Error::invalid("not a Git repository")) }
    /// The main line, where a merge stands for all that it brought in.
    pub fn past(&self, rev: &str, commits: usize) -> Result<Arc<Past>> { self.past_of(rev, commits, true) }
    /// Every commit as its author made it, on whatever branch.
    pub fn whole_past(&self, rev: &str, commits: usize) -> Result<Arc<Past>> { self.past_of(rev, commits, false) }
    fn past_of(&self, rev: &str, commits: usize, main: bool) -> Result<Arc<Past>> {
        self.shared(&format!("past {commits} {rev} {main}"), || {
            let vcs = self.repository()?;
            let log = if main { vcs.history(rev, commits)? } else { vcs.commits(rev, commits)? };
            Ok(Past { rev: rev.into(), commits, fix: log.iter().map(|c| is_fix(&self.config.history, &c.commit.summary)).collect(), files: churn(&log), log })
        })
    }
    /// How many lines each commit of `past` changed, in the same order.
    pub fn sizes(&self, past: &Past) -> Result<Arc<Vec<Vec<LineCount>>>> { self.shared(&format!("sizes {} {}", past.commits, past.rev), || self.repository()?.line_history(&past.rev, past.commits)) }
    /// Past commits and the change that the parameters name.
    pub fn candidates(&self) -> Result<Candidates> {
        let change = self.change()?;
        let past = self.past(&change.from, self.params.usize("commits"))?;
        Ok(Candidates { sizes: self.sizes(&past)?, past, change: Some(change).filter(|c| !c.all.files.is_empty()) })
    }
    /// The change that the parameters `from` and `to` name.
    pub fn change(&self) -> Result<Arc<Change>> {
        let (from, to) = (self.params.str("from"), Some(self.params.str("to")).filter(|t| !t.is_empty()));
        self.shared(&format!("change {:?}", (from, to)), || {
            let vcs = self.repository()?;
            let base = if from.is_empty() { to.map_or("HEAD".to_string(), |t| format!("{t}^")) } else { vcs.merge_base(from, to.unwrap_or("HEAD"))? };
            let (mut base, mut to) = (base, to.map(String::from));
            let mut all = (self.changes)(&base, to.as_deref())?;
            let mut title = match (&to, from) { (None, "") => "uncommitted changes".to_string(), (None, f) => format!("changes since {f}"), (Some(t), "") => format!("commit {t}"), (Some(t), f) => format!("changes from {f} to {t}") };
            if all.files.is_empty() && from.is_empty() && to.is_none() && vcs.history("HEAD", 2)?.len() == 2 {
                (base, to, title) = ("HEAD^".into(), Some("HEAD".into()), "the last commit".into());
                all = (self.changes)(&base, to.as_deref())?;
            }
            let (mut lines, mut sizes): (Lines, BTreeMap<String, LineCount>) = Default::default();
            for h in vcs.hunks(&base, to.as_deref())? {
                if h.new.1 > 0 { lines.entry(h.path.clone()).or_default().push((h.new.0, h.new.0 + h.new.1 - 1)); }
                let c = sizes.entry(h.path.clone()).or_insert(LineCount { path: h.path, added: 0, deleted: 0 });
                (c.added, c.deleted) = (c.added + h.new.1, c.deleted + h.old.1);
            }
            // Files Git does not know yet are new from the first line to the last.
            for f in all.files.iter().filter(|f| f.kind == ChangeKind::Added) {
                if to.is_none() && !lines.contains_key(&f.path) && let Some(s) = self.files.source(&f.path) {
                    let n = s.lines().count() as u32;
                    lines.insert(f.path.clone(), vec![(1, n.max(1))]);
                    sizes.insert(f.path.clone(), LineCount { path: f.path.clone(), added: n, deleted: 0 });
                }
            }
            // Of several commits, the last speaks for all.
            let commit = match &to { Some(t) => vcs.history(t, 1)?.pop().map(|c| c.commit), None => None };
            Ok(Change { title, all, lines, from: base, to, sizes: sizes.into_values().collect(), commit })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn c(id: &str, ch: &[(&str, Option<&str>)]) -> CommitChanges {
        CommitChanges { commit: Commit { id: id.into(), author: "a".into(), time: 0, summary: id.into() }, merge: false, changes: ch.iter().map(|(p, o)| FileChange { kind: ChangeKind::Modified, path: p.to_string(), old_path: o.map(String::from), old_blob: None, new_blob: None, others: vec![] }).collect() }
    }
    #[test]
    fn churn_follows_renames_and_swaps() {
        // Newest first: b edited; a renamed to b; a edited.
        let r = churn(&[c("x", &[("b", None)]), c("x", &[("b", Some("a"))]), c("x", &[("a", None)])]);
        assert_eq!(r, BTreeMap::from([("b".to_string(), vec![0, 1, 2])]));
        let r = churn(&[c("x", &[("a", Some("b")), ("b", Some("a"))]), c("x", &[("a", None)])]);
        assert_eq!(r["b"], vec![0, 1]);
        assert_eq!(r["a"], vec![0]);
    }
    #[test]
    fn each_change_is_judged_by_what_was_known_then() {
        let l = |p: &str| LineCount { path: p.into(), added: 1, deleted: 0 };
        let log = vec![c("move", &[("b", Some("a"))]), c("fix crash", &[("a", None)]), c("start", &[("a", None)])];
        let past = Past { rev: "HEAD".into(), commits: 9, fix: log.iter().map(|c| is_fix(&Default::default(), &c.commit.summary)).collect(), files: churn(&log), log };
        let all = Candidates { past: Arc::new(past), sizes: Arc::new(vec![vec![l("b")], vec![l("a")], vec![l("a"), l("d/x")]]), change: None };
        let count = |only_fixes: bool| remembered(&all.list(), |n: &f64, _| *n, |n, c| *n += (c.fix || !only_fixes) as u8 as f64);
        assert_eq!(count(false), [0.0, 1.0, 2.0]);
        assert_eq!(count(true), [0.0, 0.0, 1.0]);
        assert_eq!(all.past.touches("b").iter().map(|t| t.1.path.as_str()).collect::<Vec<_>>(), ["b", "a", "a"]);
    }
    #[test]
    fn fixes_are_known_by_their_words() {
        let usual = Default::default();
        assert!(is_fix(&usual, "Fix: race in x") && is_fix(&usual, "resolve crash (#12)") && !is_fix(&usual, "fix typo") && !is_fix(&usual, "prefix names"));
        let own = toml_value::History { fix_words: Some(vec!["Behebt".into()]), not_fix_words: Some(vec![]) };
        assert!(is_fix(&own, "behebt Absturz") && !is_fix(&own, "fix crash"));
    }
}
