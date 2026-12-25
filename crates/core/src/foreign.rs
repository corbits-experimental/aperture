//! What other programs say about this project.

use std::collections::{BTreeMap, BTreeSet};

/// The file of the project that a path means, which may be written as on the
/// disk of another machine: the longest end of it that is one.
pub fn file(path: &str, all: &BTreeSet<String>) -> Option<String> {
    let path = path.replace('\\', "/");
    let parts: Vec<&str> = path.strip_prefix("file://").unwrap_or(&path).split('/').filter(|s| !s.is_empty() && *s != ".").collect();
    (0..parts.len()).map(|i| parts[i..].join("/")).find(|p| all.contains(p))
}
/// The same for all the files that one program names in `at`. Full paths begin
/// alike if they are ours, wherever that was; a library may have a
/// `src/lib.rs` too.
pub fn files(names: &[String], at: &str, here: Option<&std::path::Path>, all: &BTreeSet<String>) -> Vec<Option<String>> {
    let full = |n: &str| n.starts_with('/') || n.starts_with("file://") || n.as_bytes().get(1) == Some(&b':');
    let found: Vec<Option<String>> = names.iter().map(|n| file_near(n, at, all)).collect();
    let before = |n: &str, f: &str| n.len().checked_sub(f.len()).map(|i| n[..i].to_string());
    let mut roots: BTreeMap<String, usize> = BTreeMap::new();
    for (n, f) in names.iter().zip(&found).filter(|(n, _)| full(n)) { if let Some(r) = f.as_ref().and_then(|f| before(n, f)) { *roots.entry(r).or_default() += 1; } }
    let here = here.map(|h| h.to_string_lossy().replace('\\', "/") + "/").filter(|h| roots.contains_key(h));
    // Of two that fit as many, the one nearer to the top.
    let root = here.or_else(|| roots.into_iter().max_by_key(|(r, n)| (*n, std::cmp::Reverse(r.len()))).map(|x| x.0));
    names.iter().zip(found).map(|(n, f)| f.filter(|f| !full(n) || before(n, f) == root)).collect()
}
/// The same for a program that ran in a folder around `at`, the file in which
/// it says so.
fn file_near(path: &str, at: &str, all: &BTreeSet<String>) -> Option<String> {
    let mut dir = at;
    while !path.starts_with('/') && let Some((up, _)) = dir.rsplit_once('/') {
        dir = up;
        let mut v: Vec<&str> = dir.split('/').collect();
        for p in path.split(['/', '\\']) { match p { "" | "." => {} ".." => { v.pop(); } p => v.push(p) } }
        let p = v.join("/");
        if all.contains(&p) { return Some(p); }
    }
    file(path, all)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_of_other_machines() {
        let all = BTreeSet::from(["src/a.ts".to_string(), "packages/x/src/a.ts".into()]);
        let near = |p: &str, at: &str| file_near(p, at, &all);
        assert_eq!(near("src/a.ts", "coverage/lcov.info").as_deref(), Some("src/a.ts"));
        assert_eq!(near("src/a.ts", "packages/x/coverage/lcov.info").as_deref(), Some("packages/x/src/a.ts"));
        assert_eq!(near("../src/a.ts", "packages/x/coverage/lcov.info").as_deref(), Some("packages/x/src/a.ts"));
        assert_eq!(near("/home/ci/work/packages/x/src/a.ts", "lcov.info").as_deref(), Some("packages/x/src/a.ts"));
        assert_eq!(near("C:\\work\\src\\a.ts", "lcov.info").as_deref(), Some("src/a.ts"));
        assert_eq!(near("/usr/lib/z.ts", "lcov.info"), None);
        let names = ["/ci/app/src/a.ts", "/ci/app/packages/x/src/a.ts", "/home/.cargo/dep-1/src/a.ts"].map(String::from);
        assert_eq!(files(&names, "lcov.info", None, &all), [Some("src/a.ts".to_string()), Some("packages/x/src/a.ts".into()), None]);
        assert_eq!(files(&names[1..], "lcov.info", Some("/home/.cargo/dep-1".as_ref()), &all), [None, Some("src/a.ts".to_string())]);
    }
}
