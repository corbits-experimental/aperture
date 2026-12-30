//! The project as it was: any ability asks an old version the way it asks the
//! present one.

use aperture_model::*;
use aperture_module_api::*;
use std::sync::{Arc, Mutex};

/// May this file decide how code is read, or what a package offers?
pub fn decides(cx: &AnalysisContext, path: &str) -> bool { path.rsplit(['/', '.']).next().is_some_and(|e| cx.files.languages().iter().any(|l| cx.files.semantics(l).settings.contains(&e))) }

/// Projects up to this size stay open until the index changes, so that a
/// server need not open them for each request.
pub(crate) const STAYS: Limit = Limit::new("kept_version_files", 3_000, "Files up to which an older version of the project stays in memory between requests to a server.").within(0, 10_000_000);

pub(crate) const MOST: Limit = Limit::new("version_files", 40_000, "Files up to which an older version of the project is opened to compare with it; that takes about a second for 2,000 files.").within(0, 10_000_000);

/// Asks another project something, and gives back what it says.
/// It is part of what `cx` does: who stops one stops both.
pub fn ask<T: Send + 'static>(cx: &AnalysisContext, there: &dyn Opened, work: impl FnOnce(&AnalysisContext) -> Result<T> + Send + 'static) -> Result<T> {
    let out: Arc<Mutex<Option<T>>> = Default::default();
    let (to, watch) = (out.clone(), cx.progress.clone());
    there.ask(Box::new(move |cx| { *to.lock().unwrap() = Some(work(&AnalysisContext { progress: &watch, params: cx.params.clone(), ..*cx })?); Ok(()) }))?;
    out.lock().unwrap().take().ok_or_else(|| Error::invalid("the other project gave no answer"))
}

/// Does `work` with the project as it was at `rev`, read by the same settings.
/// What it is given knows nothing of history, for it is a version of its own.
/// All that ask for one version in one request share it.
pub fn at<T: Send + 'static>(cx: &AnalysisContext, rev: &str, work: impl FnOnce(&AnalysisContext) -> Result<T> + Send + 'static) -> Result<T> { version(cx, rev, None, work) }
fn version<T: Send + 'static>(cx: &AnalysisContext, rev: &str, history: Option<&str>, work: impl FnOnce(&AnalysisContext) -> Result<T> + Send + 'static) -> Result<T> {
    let Some(vcs) = cx.vcs else { return Err(Error::invalid("older versions need a Git repository")) };
    let wanted = |p: &str| cx.files.language(p).is_some() || decides(cx, p);
    let inside = |p: &str| std::path::Path::new(p).components().all(|c| matches!(c, std::path::Component::Normal(_)));
    // Changes are about files of any kind. Otherwise it is enough to know of
    // the others that they are there, as code may import a picture.
    let (list, others): (Vec<(String, BlobId)>, Vec<_>) = vcs.files_at(rev)?.into_iter().filter(|(p, _)| inside(p)).partition(|(p, _)| history.is_some() || wanted(p));
    if list.len() > cx.limit(&MOST) { return Err(Error::invalid(format!("{rev} has {} files, more than `version_files` in [limits] allows to open for a comparison ({})", list.len(), cx.limit(&MOST)))); }
    // The same files are the same version, whatever it is called.
    let key = list.iter().map(|(p, b)| format!("{p} {b}")).chain(others.iter().map(|x| x.0.clone())).fold(0u64, |h, x| h.rotate_left(5) ^ stable_hash(x.as_bytes()));
    let few = list.len() <= cx.limit(&STAYS);
    let open = || {
        let _step = cx.progress.step(format!("open the project as it was at {rev}"), 0);
        let text = vcs.blobs(&list.iter().map(|f| f.1).collect::<Vec<_>>())?;
        (cx.open)(list.iter().zip(text).filter_map(|((p, _), t)| Some((p.clone(), t?))).chain(others.iter().map(|x| (x.0.clone(), vec![]))).collect(), history)
    };
    let key = format!("version {key:016x} {}", history.unwrap_or_default());
    let there = if few { cx.kept(&key, open)? } else { cx.shared(&key, open)? };
    ask(cx, &**there, work)
}

/// The same work with the version before the change that the parameters name,
/// and with the one after it. Both know the same kind of facts: what a
/// compiler said about the files as they are now, nobody said about the others.
pub fn both<T: Send + 'static>(cx: &AnalysisContext, work: impl Fn(&AnalysisContext) -> Result<T> + Clone + Send + 'static) -> Result<(T, T)> {
    let c = cx.change()?;
    let before = at(cx, &c.from, work.clone())?;
    let now = match &c.to {
        Some(to) if !told(cx)? && present_is(cx, to)? => work(cx)?,
        Some(to) => at(cx, to, work)?,
        None if told(cx)? => ask(cx, &**present(cx)?, work)?,
        None => work(cx)?,
    };
    Ok((before, now))
}
/// Did another program, such as a compiler, say something about the present files?
fn told(cx: &AnalysisContext) -> Result<bool> { Ok(cx.graph()?.nodes().any(|(_, n)| ViewId::ALL.iter().any(|v| *v != ViewId::Syntax && n.seen_by(*v)))) }
/// What to say of a comparison that [`both`] made.
pub fn leveled(cx: &AnalysisContext) -> Result<Option<&'static str>> { Ok((cx.change()?.to.is_none() && told(cx)?).then_some("Both versions are compared by syntax alone, as the imported index knows only the present one.")) }
/// The files as they are now, without what other programs said about them.
fn present(cx: &AnalysisContext) -> Result<Arc<Arc<dyn Opened>>> {
    cx.kept("version present", || (cx.open)(cx.files.paths().into_iter().filter_map(|p| { let t = cx.files.source(&p)?; Some((p, t.into_bytes())) }).collect(), None))
}
/// Are the files that were read those of `rev`, without edits and additions?
fn present_is(cx: &AnalysisContext, rev: &str) -> Result<bool> {
    let vcs = cx.repository()?;
    if !vcs.diff(rev, None)?.is_empty() { return Ok(false); }
    let there: std::collections::HashSet<String> = vcs.files_at(rev)?.into_iter().map(|f| f.0).collect();
    Ok(cx.files.paths().iter().all(|p| there.contains(p)))
}
/// A change that ends in an older version is judged there, by the files and the
/// history of that time: who uses what, which tests exist, which lines are where.
pub fn in_its_version(cx: &AnalysisContext) -> Result<Option<Report>> {
    let to = if cx.params.0.contains_key("to") && cx.params.0.contains_key("from") { cx.params.str("to") } else { "" };
    if to.is_empty() || present_is(cx, to)? { return Ok(None); }
    let Some(rev) = cx.repository()?.history(to, 1)?.pop().map(|c| c.commit.id) else { return Ok(None) };
    // Better than nothing, but never silently.
    let here = |why: String| -> Result<Option<Report>> {
        let Some(a) = known(cx, cx.id) else { return Ok(None) };
        Ok(Some(a.run(cx)?.note(format!("{why}, so the files as they are now stood in for those of {to}: lines, uses and tests may differ. Check out {to} to be sure."))))
    };
    let files = cx.repository()?.files_at(&rev)?.len();
    if files > cx.limit(&MOST) { return here(format!("{to} has {files} files, more than `version_files` in [limits] allows to open")); }
    let (id, params) = (cx.id.to_string(), cx.params.clone());
    let r = version(cx, &rev, Some(&rev), move |there| match known(there, &id) {
        Some(a) => a.run(&AnalysisContext { id: &id, nested: false, params, ..*there }).map(Some),
        None => Ok(None),
    })?;
    match r { Some(r) => Ok(Some(r)), None => here(format!("{} belongs to another program", cx.id)) }
}
fn known(cx: &AnalysisContext, id: &str) -> Option<Arc<dyn Analysis>> { cx.analyses.iter().find(|a| a.manifest().id == id).cloned() }
