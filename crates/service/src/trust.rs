//! Which projects may run their own programs. Kept in the user's home, never
//! in the project, and bound to the exact plugins and indexers that were reviewed.

use aperture_lib::model::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn file() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))?;
    Some(base.join("aperture/trusted.json"))
}
fn load() -> BTreeMap<String, String> { file().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
fn digest(root: &Path) -> Result<String> { Ok(format!("{:016x}", stable_hash(&{ let c = aperture_lib::read_config(root)?; serde_json::to_vec(&("2", c.plugins, c.indexers)) }.unwrap_or_default()))) }

/// When trust was last given or taken anywhere.
pub(crate) fn changed() -> Option<std::time::SystemTime> { std::fs::metadata(file()?).ok()?.modified().ok() }

pub fn is_trusted(root: &Path) -> bool {
    let Ok(root) = root.canonicalize() else { return false };
    load().get(root.to_string_lossy().as_ref()).is_some_and(|d| digest(&root).is_ok_and(|x| x == *d))
}
pub fn trust(root: &Path, yes: bool) -> Result<()> {
    let root = root.canonicalize()?;
    let f = file().ok_or_else(|| Error::invalid("HOME is not set"))?;
    let mut m = load();
    if yes { m.insert(root.to_string_lossy().into(), digest(&root)?); } else { m.remove(root.to_string_lossy().as_ref()); }
    std::fs::create_dir_all(f.parent().unwrap())?;
    let tmp = f.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&m).unwrap_or_default())?;
    Ok(std::fs::rename(tmp, f)?)
}
