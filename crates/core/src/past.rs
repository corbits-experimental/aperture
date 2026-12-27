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
pub fn at<T: Send + 'static>(cx: &AnalysisContext, rev: &str, work: impl FnOnce(&AnalysisContext) -> Result<T> + Send + 'static) -> Result<T> {
    let Some(vcs) = cx.vcs else { return Err(Error::invalid("older versions need a Git repository")) };
    let wanted = |p: &str| cx.files.language(p).is_some() || decides(cx, p);
    let inside = |p: &str| std::path::Path::new(p).components().all(|c| matches!(c, std::path::Component::Normal(_)));
    let list: Vec<(String, BlobId)> = vcs.files_at(rev)?.into_iter().filter(|(p, _)| wanted(p) && inside(p)).collect();
    if list.len() > cx.limit(&MOST) { return Err(Error::invalid(format!("{rev} has {} files, more than `version_files` in [limits] allows to open for a comparison ({})", list.len(), cx.limit(&MOST)))); }
    // The same files are the same version, whatever it is called.
    let key = list.iter().fold(0u64, |h, (p, b)| h.rotate_left(5) ^ stable_hash(format!("{p} {b}").as_bytes()));
    let few = list.len() <= cx.limit(&STAYS);
    let open = || {
        let _step = cx.progress.step(format!("open the project as it was at {rev}"), 0);
        let text = vcs.blobs(&list.iter().map(|f| f.1).collect::<Vec<_>>())?;
        (cx.open)(list.iter().zip(text).filter_map(|((p, _), t)| Some((p.clone(), t?))).collect())
    };
    let key = format!("version {key:016x}");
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
    cx.kept("version present", || (cx.open)(cx.files.paths().into_iter().filter_map(|p| { let t = cx.files.source(&p)?; Some((p, t.into_bytes())) }).collect()))
}
