//! Commits, people, and what changed; and which files are risky.

use super::*;
use crate::plan::{Set, Source, Test};
use crate::words::*;
use aperture_store_api::{Commit, CommitChanges, FileChange};
use rustc_hash::FxHashSet;
use std::collections::BTreeMap;

/// Which functions a commit touched takes reading old code; which files it
/// touched is known at once. So each has its own relations.
const FILES: &[Type] = &["file", "directory"];
const FN: &[Type] = &["function"];
const DEFINED: &[Type] = &["function", "type", "symbol"];
pub struct History;
impl Supplier for History {
    fn words(&self) -> Words {
        let is = |s: &str| Test::Is(Val::text(s));
        let of_commit = |word, sort, col| Prop { word, of: &["commit"], sort, from: Source::new("commits", col), old: None };
        let mut verbs = vec![];
        for (things, touched, worked) in [(FILES, "touchedfiles", "workedonfiles"), (FN, "touchedfunctions", "workedonfunctions")] { verbs.extend([Verb::new("touches|touched|touch", &["commit"] as &[Type], things, touched), Verb::new("touches|touched|touch", &["person"], things, worked)]); }
        let per = |word, sort, files, functions| [(FILES, files), (FN, functions)].map(|(of, rel)| Prop { word, of, sort, from: Source::new(rel, 1), old: None });
        let mut props = vec![];
        props.extend(per("owner", Sort::Choice, "fileownername", "functionownername"));
        props.extend(per("changes", Sort::Number, "filechanges", "functionchanges"));
        Words {
            kinds: vec![Kind { word: "commits", gives: "commit", set: Set::from("commits", vec![], 0) }, Kind { word: "people|authors", gives: "person", set: Set::from("people", vec![], 0) }],
            was: vec![
                ("commits", Was::Doer("commits", "touches")), ("people|authors|author", Was::Doer("people", "touches")), ("touched by|changed by|modified by", Was::Passive("touches")), ("touching|changing", Was::Active("touches")),
                ("written by|made by|authored by", Was::Say("c.author = \"…\"")), ("owned by", Was::Say("f.owner = \"…\"")), ("owner", Was::Say("f.owner")), ("owns", Was::Say("f.owner = \"…\"")),
            ],
            verbs,
            beside: vec![("commit", &["author", "date"])],
            props: vec![
                of_commit("name|sha|hash", Sort::Text, 1), of_commit("date|time", Sort::Date, 2), of_commit("is_fix|fix", Sort::YesNo, 3), of_commit("is_merge|merge", Sort::YesNo, 6), of_commit("author|contributor", Sort::Choice, 4), of_commit("message", Sort::Text, 5),
                Prop { word: "name", of: &["person"], sort: Sort::Text, from: Source::new("people", 1), old: None }
            ].into_iter().chain(props).collect(),
            since: vec![Since { word: "changed", of: ALL_DEFINED, rel: "changed", tests: vec![(2, is("changed"))] }, Since { word: "added", of: ALL_DEFINED, rel: "changed", tests: vec![(2, is("added"))] }, Since { word: "signature changed", of: DEFINED, rel: "changed", tests: vec![(2, is("signature"))] }],
            ..Default::default()
        }
    }
    fn relations<'a>(&self, s: &'a Setting<'a>, db: &mut Database<'a>) {
        let (cx, g) = (s.cx, &s.graph);
        let past = move || if s.history { let p = cx.whole_past("HEAD", s.commits)?; if p.log.len() == s.commits && let Some(c) = p.log.last() { s.note(format!("History was read back to {}, the last {} commits; `commits` reads more.", aperture_model::date(c.commit.time), s.commits)); } Ok(p) } else { Err(Error::invalid(if s.old { "history cannot be asked about at an old version" } else { "this is not a Git repository, so it has no history" })) };
        let commit = move |c: &Commit| { let short: String = c.id.chars().take(8).collect(); s.make("commit", &c.id, &format!("{short} {}", c.summary), None) };
        let person = move |n: &str| s.make("person", n, n, None);
        let dir = move |d: &str| s.make("directory", d, d, None);
        db.add(Listed::new("commits", &["commit", "name", "time", "fix", "author", "message", "merge"], move || { let p = past()?; Ok(p.log.iter().zip(&p.fix).map(|(c, f)| (vec![Val::Id(commit(&c.commit)), Val::text(&c.commit.id), Val::Int(c.commit.time), yes(*f), Val::text(&c.commit.author), Val::text(&c.commit.summary), yes(c.merge)], true)).collect()) }));
        db.add(Listed::new("people", &["person", "name"], move || Ok(past()?.log.iter().map(|c| &c.commit.author).collect::<std::collections::BTreeSet<_>>().into_iter().map(|a| (vec![Val::Id(person(a)), Val::text(a)], true)).collect())));
        // Files by their present path, also from before they were renamed, and
        // what else was at that path before.
        let files = move || -> Result<Facts> { let p = past()?; let by_path = p.log.iter().flat_map(|c| c.changes.iter().flat_map(|x| std::iter::once(&x.path).chain(&x.old_path)).filter_map(|x| Some((vec![Val::Id(commit(&c.commit)), Val::Id(s.around.file(x)?)], true)))); let mut out: Facts = p.files.iter().filter_map(|(f, v)| Some((s.around.file(f)?, v))).flat_map(|(f, v)| v.iter().map(|i| (vec![Val::Id(commit(&p.log[*i].commit)), Val::Id(f)], true)).collect::<Vec<_>>()).chain(by_path).collect(); out.sort(); out.dedup(); Ok(out) };
        let functions = move || -> Result<Facts> { let p = past()?; Ok(touched(s, &p)?.into_iter().map(|(c, f)| (vec![Val::Id(commit(&p.log[c].commit)), Val::Id(f)], true)).collect()) };
        // A directory was touched by what changed in it at the time, also if that
        // has moved or gone since.
        let files_and_above = move || -> Result<Facts> {
            let p = past()?;
            let mut out: rustc_hash::FxHashSet<(Val, Val)> = Default::default();
            for c in &p.log {
                let id = Val::Id(commit(&c.commit));
                for f in c.changes.iter().flat_map(|x| std::iter::once(&x.path).chain(&x.old_path)) { out.extend(above(f).into_iter().map(|d| (id.clone(), Val::Id(dir(d))))); }
            }
            Ok(files()?.into_iter().chain(out.into_iter().map(|(c, d)| (vec![c, d], true))).collect())
        };
        type Touched<'a> = std::rc::Rc<dyn Fn() -> Result<Facts> + 'a>;
        for (all, [touched, worked, name, count]) in [
            (std::rc::Rc::new(files_and_above) as Touched, ["touchedfiles", "workedonfiles", "fileownername", "filechanges"]),
            (std::rc::Rc::new(functions) as Touched, ["touchedfunctions", "workedonfunctions", "functionownername", "functionchanges"]),
        ] {
            // How often each person changed each thing.
            let a = all.clone();
            let work = std::rc::Rc::new(move || -> Result<BTreeMap<Val, BTreeMap<String, i64>>> {
                let p = past()?;
                let by: FxHashMap<Val, &str> = p.log.iter().map(|c| (Val::Id(commit(&c.commit)), c.commit.author.as_str())).collect();
                let mut out: BTreeMap<Val, BTreeMap<String, i64>> = BTreeMap::new();
                for (r, _) in a()? { *out.entry(r[1].clone()).or_default().entry(by[&r[0]].to_string()).or_default() += 1; }
                Ok(out)
            });
            let w = work.clone();
            let owners = std::rc::Rc::new(move || -> Result<Vec<(Val, String)>> { Ok(w()?.into_iter().filter_map(|(t, v)| Some((t, v.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))?.0))).collect()) });
            let o = owners.clone();
            let c = all.clone();
            db.add(Listed::new(touched, &["commit", "thing"], move || all()));
            db.add(Listed::new(worked, &["person", "thing"], move || Ok(work()?.into_iter().flat_map(|(t, v)| v.into_keys().map(move |a| (vec![Val::Id(person(&a)), t.clone()], true))).collect())));
            db.add(Listed::new(name, &["thing", "name"], move || Ok(o()?.into_iter().map(|(t, a)| (vec![t, Val::text(&a)], true)).collect())));
            db.add(Listed::new(count, &["thing", "count"], move || { let mut n: BTreeMap<Val, i64> = BTreeMap::new(); for (r, _) in c()? { *n.entry(r[1].clone()).or_default() += 1; } Ok(n.into_iter().map(|(t, n)| (vec![t, Val::Int(n)], true)).collect()) }));
        }
        db.add(Asked::new("changed", &["revision", "thing", "how"], move |rev| {
            let base = version(s, rev, true)?;
            let c = (cx.changes)(&base, None)?;
            let mut out: Facts = vec![];
            for x in &c.symbols {
                let Some(i) = x.id.and_then(|i| g.idx(i)) else { continue };
                let how: &[&str] = match x.change.as_str() { "added" => &["changed", "added"], "signature" => &["changed", "signature"], "modified" => &["changed"], _ => continue };
                for h in how { out.push((vec![id(i), Val::text(h)], true)); }
            }
            let mut dirs: std::collections::BTreeSet<&str> = Default::default();
            for f in &c.files { if let Some(i) = s.around.file(&f.path) { out.push((vec![Val::Id(i), Val::text("changed")], true)); dirs.extend(above(&f.path)); if f.old_path.is_none() && f.old_blob.is_none() { out.push((vec![Val::Id(i), Val::text("added")], true)); } } }
            out.extend(dirs.into_iter().map(|d| (vec![Val::Id(dir(d)), Val::text("changed")], true)));
            Ok(out)
        }));
        db.add(Asked::new("before", &["revision", "thing", "what", "value"], move |rev| {
            let c = (cx.changes)(&version(s, rev, false)?, None)?;
            let by: FxHashMap<usize, &SymbolChange> = c.symbols.iter().chain(&c.along).filter_map(|x| Some((g.idx(x.id?)?, x))).collect();
            let mut out: Facts = vec![];
            fn stood(out: &mut Facts, i: usize, path: &str) { for (what, v) in [("path", path), ("directory", above(path).next().unwrap_or("."))] { out.push((vec![id(i), Val::text(what), Val::text(v)], true)); } }
            let files: FxHashMap<&str, &aperture_store_api::FileChange> = c.files.iter().map(|f| (f.path.as_str(), f)).collect();
            for (i, n) in g.files() {
                match files.get(n.path()) { Some(f) if f.old_path.is_none() && f.old_blob.is_none() => {} f => stood(&mut out, i, f.and_then(|f| f.old_path.as_deref()).unwrap_or(n.path())) }
            }
            // Files: as long as now, unless they changed.
            let mut was: BTreeMap<&str, (&str, Vec<(u32, BlobId)>)> = BTreeMap::new();
            let other: FxHashSet<&str> = c.files.iter().map(|f| f.path.as_str()).collect();
            for f in &c.files { if let (Some(i), Some(b)) = (s.around.file(&f.path), f.old_blob) { was.entry(f.path.rsplit_once('.').map_or("", |x| x.1)).or_insert((&f.path, vec![])).1.push((i, b)); } }
            for (path, v) in was.values() {
                for ((i, _), f) in v.iter().zip(s.cx.files.historical(path, &v.iter().map(|x| x.1).collect::<Vec<_>>())?) { if let Some(f) = f { out.push((vec![Val::Id(*i), Val::text("lines"), Val::Int(f.lines() as i64)], true)); } }
            }
            for (i, n) in g.files().filter(|(_, n)| !other.contains(n.path())) { out.push((vec![id(i), Val::text("lines"), Val::Int(metric(&n, "lines").map_or(n.end_line, |l| l as u32) as i64)], true)); }
            for (i, n) in g.nodes().filter(|(_, n)| n.kind == NodeKind::Symbol) {
                let x = by.get(&i);
                // What is new had no value then.
                if x.is_some_and(|x| x.change == "added") { continue; }
                stood(&mut out, i, x.and_then(|x| x.old_path.as_deref()).unwrap_or(n.path()));
                let known: Vec<(String, f64)> = match x { Some(x) => x.measured.clone(), None => serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(n.attrs()).unwrap_or_default().into_iter().filter_map(|(k, v)| Some((k, v.as_f64()?))).chain([("lines".into(), (n.end_line.saturating_sub(n.line) + 1) as f64)]).collect() };
                for (k, v) in known { if MEASURED.contains(&k.as_str()) { out.push((vec![id(i), Val::text(&k), Val::Int(v.round() as i64)], true)); } }
                out.push((vec![id(i), Val::text("exported"), yes(x.map_or(n.exported, |x| x.was_exported))], true));
                let sign = match x { Some(x) if !x.before.is_empty() => &x.before, _ => n.signature() };
                if !sign.is_empty() { out.push((vec![id(i), Val::text("signature"), Val::text(sign)], true)); }
            }
            Ok(out)
        }));
    }
}
/// What is known of older versions too.
const ALL_DEFINED: &[Type] = &["function", "type", "symbol", "file", "directory"];

/// The revision that a query means by `rev`: a name, or the last commit
/// before a date. With `fork`, where this line of work left it.
pub fn version(s: &Setting, rev: &str, fork: bool) -> Result<String> {
    let Some(vcs) = s.cx.vcs.filter(|_| s.history) else { return Err(Error::invalid("older versions need a Git repository, and the project as it is now")) };
    if let Some(t) = crate::check::moment(rev, s.now) {
        let p = s.cx.past("HEAD", s.commits)?;
        return p.log.iter().find(|c| c.commit.time < t).map(|c| c.commit.id.clone()).ok_or_else(|| Error::invalid(format!("there is no commit before {rev} among the last {}", p.log.len())));
    }
    if fork { vcs.merge_base(rev, "HEAD") } else { vcs.position(rev)?; Ok(rev.into()) }
}

/// Versions of files that are read together.
const AT_ONCE: usize = 2_000;
fn named(facts: &FxHashMap<BlobId, Bodies>, b: Option<BlobId>) -> FxHashMap<&str, Vec<Body>> {
    let mut m: FxHashMap<&str, Vec<Body>> = FxHashMap::default();
    if let Some(f) = b.and_then(|b| facts.get(&b)) { for (n, code, text) in f { m.entry(n).or_default().push(Body { code: *code, text: *text }); } }
    m
}
#[derive(Clone, Copy, PartialEq)]
struct Body { code: u64, text: u64 }
/// Whether the code is the same; comments and layout may differ.
fn alike(a: &[Body], b: &[Body]) -> bool { a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.code == b.code) }
/// A function that came from another file: at which commit, from where, its
/// name there, and which it is now.
type Moved<'a> = (usize, &'a str, &'a str, u32);
/// What each commit took away: by name, from which files, and the bodies.
type Gone<'a> = FxHashMap<usize, FxHashMap<&'a str, Vec<(&'a str, Vec<Body>)>>>;
fn gone_in<'a>(facts: &'a FxHashMap<BlobId, Bodies>, c: &'a CommitChanges) -> FxHashMap<&'a str, Vec<(&'a str, Vec<Body>)>> {
    let mut m: FxHashMap<&str, Vec<(&str, Vec<Body>)>> = FxHashMap::default();
    for x in c.changes.iter().filter(|x| x.old_blob.is_some()) {
        let new = named(facts, x.new_blob);
        for (n, h) in named(facts, x.old_blob) { if !new.contains_key(n) { m.entry(n).or_default().push((&x.path, h)); } }
    }
    m
}
/// Goes from the newest change of a file on, with the names that its
/// functions had then.
fn walk<'a>(facts: &'a FxHashMap<BlobId, Bodies>, log: &'a [CommitChanges], t: &[(usize, &FileChange)], mut names: FxHashMap<&'a str, u32>, gone: &mut Gone<'a>, moved: &mut Vec<Moved<'a>>, out: &mut Vec<(usize, u32)>) {
    let of = |b: Option<BlobId>| named(facts, b);
    for (i, c) in t {
        if names.is_empty() { break; }
        let (old, new) = (of(c.old_blob), of(c.new_blob));
        // A merge that has it as one of its parents did nothing to it.
        let others: Vec<_> = c.others.iter().map(|b| of(Some(*b))).collect();
        let mut fresh: Vec<(&str, u32)> = vec![];
        for (n, h) in &new { if let Some(f) = names.get(n) { match old.get(n).or_else(|| others.iter().find_map(|o| o.get(n))) { _ if others.iter().any(|o| o.get(n) == Some(h)) => {} Some(o) if o == h => {} Some(_) => out.push((*i, *f)), None => { out.push((*i, *f)); fresh.push((n, *f)); } } } }
        for (n, f) in fresh {
            // The same body, gone from there: only if no other could be meant.
            let body = &new[n];
            let mut left = old.iter().filter(|(o, h)| alike(h, body) && !new.contains_key(*o)).map(|x| *x.0);
            match (left.next(), left.next()) {
                (Some(o), None) if new.iter().filter(|(m, h)| alike(h, body) && !old.contains_key(*m)).count() == 1 => { names.remove(n); names.insert(o, f); }
                (None, _) => {
                    let all = gone.entry(*i).or_insert_with(|| gone_in(facts, &log[*i]));
                    let Some((n, v)) = all.get_key_value(n) else { continue };
                    let mut from = v.iter().filter(|x| x.0 != c.path && alike(&x.1, body));
                    if let (Some(x), None) = (from.next(), from.next()) { names.remove(n); moved.push((*i, x.0, n, f)); }
                }
                _ => {}
            }
        }
    }
}
/// Which commits changed the body of each function that exists now, found by
/// comparing the file's functions before and after each commit. A function that
/// was renamed or moved as it is keeps its history.
fn touched(s: &Setting, past: &Past) -> Result<Vec<(usize, u32)>> {
    let mut now: BTreeMap<&str, FxHashMap<&str, u32>> = BTreeMap::new();
    for (i, n) in s.graph.nodes() { if callable(&n) { now.entry(&n.path()).or_default().insert(&n.qname(), i as u32); } }
    // Facts do not depend on the path beyond its extension, so all versions of
    // all files of a kind can be read at once.
    let mut want: BTreeMap<&str, (&str, Vec<BlobId>)> = BTreeMap::new();
    let seen: Vec<_> = now.into_iter().map(|(path, names)| (path, names, past.touches(path))).collect();
    for (path, _, t) in &seen { want.entry(path.rsplit_once('.').map_or("", |x| x.1)).or_insert((path, vec![])).1.extend(t.iter().flat_map(|(_, c)| [c.old_blob, c.new_blob].into_iter().flatten().chain(c.others.iter().copied()))); }
    for (_, blobs) in want.values_mut() { blobs.sort_unstable(); blobs.dedup(); }
    // Of each version only what is compared below, and some at a time: a long
    // history has gigabytes of facts. What was read stays in the index, so
    // whoever stops this goes on from there the next time.
    s.cx.files.may_read_history()?;
    let mut facts: FxHashMap<BlobId, Bodies> = FxHashMap::default();
    let step = s.cx.progress.step("read earlier versions of functions (new ones only; they are kept for next time)", want.values().map(|x| x.1.len()).sum());
    for (path, blobs) in want.values() {
        for some in blobs.chunks(AT_ONCE) {
            for (b, f) in some.iter().zip(s.cx.files.bodies(path, some)?) {
                step.tick()?;
                if let Some(f) = f { facts.insert(*b, f); }
            }
        }
    }
    drop(step);
    s.cx.files.history_was_read()?;
    let mut out = vec![];
    // Of each file, from its newest change on: under which names its functions
    // went before. What came from another file goes on there.
    let (mut moved, mut gone): (Vec<Moved>, Gone) = Default::default();
    let mut files = vec![];
    for (_, names, t) in seen { walk(&facts, &past.log, &t, names, &mut gone, &mut moved, &mut out); files.push(t); }
    // Each step leads to an older commit, so this ends.
    while !moved.is_empty() {
        let need: FxHashSet<(usize, &str)> = moved.iter().map(|m| (m.0, m.1)).collect();
        let at: FxHashMap<(usize, &str), (usize, usize)> = files.iter().enumerate().flat_map(|(k, t)| t.iter().enumerate().map(move |(j, (i, c))| ((*i, c.path.as_str()), (k, j)))).filter(|x| need.contains(&x.0)).collect();
        for (i, path, n, f) in std::mem::take(&mut moved) { if let Some((k, j)) = at.get(&(i, path)) { walk(&facts, &past.log, &files[*k][j + 1..], [(n, f)].into_iter().collect(), &mut gone, &mut moved, &mut out); } }
    }
    Ok(out)
}

/// The risk score of files, 0 to 100.
pub struct Risk;
impl Supplier for Risk {
    fn words(&self) -> Words { Words { props: vec![Prop { word: "risk", of: &["file"], sort: Sort::Number, from: Source::new("risk", 1), old: None }], ..Default::default() } }
    fn relations<'a>(&self, s: &'a Setting<'a>, db: &mut Database<'a>) {
        db.add(Listed::new("risk", &["thing", "score"], move || {
            if !s.history { return Err(Error::invalid("risk is judged from history, which cannot be asked about here")); }
            let r = (s.cx.run)("risk", serde_json::json!({ "limit": 1_000_000 }))?;
            let Shape::Ranking { items, .. } = r.shape else { return Err(Error::invalid("risk gave no ranking")) };
            let by: FxHashMap<&str, i64> = items.iter().map(|i| (i.at.path.as_str(), (i.value * 100.0).round() as i64)).collect();
            Ok(s.graph.nodes().filter(|(_, n)| n.kind == NodeKind::File).filter_map(|(i, n)| Some((vec![id(i), Val::Int(*by.get(n.path())?)], true))).collect())
        }));
    }
}
