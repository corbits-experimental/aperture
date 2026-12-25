//! The project as it was: any ability asks an old version the way it asks the
//! present one.

use aperture_model::*;
use aperture_module_api::*;
use std::sync::{Arc, Mutex};

/// May this file decide how code is read, or what a package offers?
pub fn decides(path: &str) -> bool { matches!(path.rsplit(['/', '.']).next(), Some("json" | "toml" | "mod" | "work" | "cfg")) }

/// Does `work` with the project as it was at `rev`, read by the same settings.
/// What it is given knows nothing of history, for it is a version of its own.
pub fn at<T: Send + 'static>(cx: &AnalysisContext, rev: &str, work: impl FnOnce(&AnalysisContext) -> Result<T> + Send + 'static) -> Result<T> {
    let Some(vcs) = cx.vcs else { return Err(Error::invalid("older versions need a Git repository")) };
    let wanted = |p: &str| cx.files.language(p).is_some() || decides(p);
    let inside = |p: &str| std::path::Path::new(p).components().all(|c| matches!(c, std::path::Component::Normal(_)));
    let list: Vec<(String, BlobId)> = vcs.files_at(rev)?.into_iter().filter(|(p, _)| wanted(p) && inside(p)).collect();
    let text = vcs.blobs(&list.iter().map(|f| f.1).collect::<Vec<_>>())?;
    let files = list.into_iter().zip(text).filter_map(|((p, _), t)| Some((p, t?))).collect();
    let out: Arc<Mutex<Option<T>>> = Default::default();
    let to = out.clone();
    (cx.open)(files, Box::new(move |old| { *to.lock().unwrap() = Some(work(old)?); Ok(()) }))?;
    out.lock().unwrap().take().ok_or_else(|| Error::invalid("the older version gave no answer"))
}
