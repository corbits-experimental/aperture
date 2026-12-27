//! A small shop with a past, whose answers are known. `history.txt` lists
//! commits as `=== author | days ago | message | tag`, each followed by files
//! to write (`--- path`) or to touch with one more comment (`+++ path`).

use std::path::Path;
use std::process::Command;

const HISTORY: &str = include_str!("history.txt");
fn git(root: &Path, args: &[&str], who: &str, days: i64) {
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64 - days * 86_400;
    let o = Command::new("git").arg("-C").arg(root).args(["-c", "commit.gpgsign=false", "-c", "maintenance.auto=false", "-c", "core.hooksPath=/dev/null", "-c", "init.defaultBranch=main"]).args(args)
        .envs([("GIT_AUTHOR_NAME", who), ("GIT_COMMITTER_NAME", who), ("GIT_AUTHOR_EMAIL", "shop@example.com"), ("GIT_COMMITTER_EMAIL", "shop@example.com"), ("GIT_CONFIG_GLOBAL", "/dev/null")])
        .envs([("GIT_AUTHOR_DATE", format!("{at} +0000")), ("GIT_COMMITTER_DATE", format!("{at} +0000"))]).output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}
/// Write the shop here. The last commit is on the branch `work`, one ahead of
/// `main`.
pub fn build(root: &Path) {
    git(root, &["init", "-q"], "x", 0);
    let all: Vec<&str> = HISTORY.strip_prefix("=== ").unwrap().split("\n=== ").collect();
    for (n, c) in all.iter().enumerate() {
        let (head, body) = c.split_once('\n').unwrap_or((c, ""));
        let h: Vec<&str> = head.split('|').map(str::trim).collect();
        let days: i64 = h[1].parse().unwrap();
        let mut file: Option<(String, String)> = None;
        let write = |f: Option<(String, String)>| if let Some((p, t)) = f { let p = root.join(p); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, t).unwrap(); };
        for l in body.lines() {
            if let Some(p) = l.strip_prefix("--- ") { write(file.replace((p.into(), String::new()))); }
            else if let Some(p) = l.strip_prefix("+++ ") { write(file.take()); let p = root.join(p); let t = std::fs::read_to_string(&p).unwrap(); std::fs::write(&p, format!("{t}// note {n}\n")).unwrap(); }
            else if let Some(f) = &mut file { f.1 += l; f.1.push('\n'); }
        }
        write(file);
        if n + 1 == all.len() { git(root, &["checkout", "-q", "-b", "work"], h[0], days); }
        git(root, &["add", "-A"], h[0], days);
        git(root, &["commit", "-q", "-m", h[2]], h[0], days);
        if !h[3].is_empty() && h[3] != "main" { git(root, &["tag", h[3]], h[0], days); }
    }
}
