#![allow(dead_code)]
use aperture_lib::{Aperture, Options};
use std::path::Path;
use std::process::Command;

pub fn write(root: &Path, files: &[(&str, &str)]) {
    for (p, s) in files { let f = root.join(p); std::fs::create_dir_all(f.parent().unwrap()).unwrap(); std::fs::write(f, s).unwrap(); }
}
pub fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, Aperture) {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), files);
    let a = open(d.path());
    (d, a)
}
pub fn open(root: &Path) -> Aperture {
    let a = Aperture::open(root, Options { ephemeral: true, ..Default::default() }).unwrap();
    a.refresh().unwrap();
    a
}
pub fn git(root: &Path, args: &[&str]) {
    let o = Command::new("git").current_dir(root).args(["-c", "user.name=Ann", "-c", "user.email=ann@example.com", "-c", "commit.gpgsign=false", "-c", "maintenance.auto=false", "-c", "init.defaultBranch=main"]).args(args).output().unwrap();
    assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
}
pub fn commit(root: &Path, msg: &str) { git(root, &["add", "-A"]); git(root, &["commit", "-q", "-m", msg]); }
