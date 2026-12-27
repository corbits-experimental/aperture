//! Cases about history: commits in the folder of the case, one after another.
//! In place of files a case has steps: `=== Ann: message` begins a commit, and
//! in it `+++ path` a file with its new text, `mv a b` and `rm a` what they
//! say, and `$ …` a Git command.
use crate::cases::Case;
use crate::facts::{self, Facts, Said};
use aperture_lib::{Aperture, model::*};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Without Git's own maintenance: it runs in the background and removes empty
/// folders of objects while the next commit writes into them.
pub fn git(root: &Path, args: &[&str], who: &str, when: usize) -> String {
    let mail = format!("{}@example.com", who.to_lowercase());
    let at = format!("{} +0000", 1_700_000_000 + when * 86_400);
    let o = Command::new("git").args(["-c", "commit.gpgsign=false", "-c", "maintenance.auto=false", "-c", "core.hooksPath=/dev/null"]).args(args).current_dir(root)
        .env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_SYSTEM", "/dev/null")
        .envs([("GIT_AUTHOR_NAME", who), ("GIT_COMMITTER_NAME", who), ("GIT_AUTHOR_EMAIL", &mail), ("GIT_COMMITTER_EMAIL", &mail), ("GIT_AUTHOR_DATE", &at), ("GIT_COMMITTER_DATE", &at)]).output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap()
}

pub fn lay_out(cases: &[Case], to: &Path) -> Vec<PathBuf> {
    let root = to.join("pool");
    std::fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"], "Zoe", 0);
    let mut when = 0;
    for c in cases {
        let dir = root.join(&c.name);
        std::fs::create_dir_all(&dir).unwrap();
        for (head, steps) in &c.files {
            let (who, message) = head.split_once(": ").unwrap_or_else(|| panic!("{}: `=== who: message`, not {head}", c.name));
            when += 1;
            let mut now: Option<PathBuf> = None;
            let mut text = String::new();
            let mut own = false;
            let put = |now: &mut Option<PathBuf>, text: &mut String| { if let Some(p) = now.take() { std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, std::mem::take(text)).unwrap(); } };
            for l in steps.lines() {
                if let Some(p) = l.strip_prefix("+++ ") { put(&mut now, &mut text); now = Some(dir.join(p)); }
                else if let Some(x) = l.strip_prefix("mv ") && now.is_none() { let (a, b) = x.split_once(' ').unwrap(); std::fs::create_dir_all(dir.join(b).parent().unwrap()).unwrap(); std::fs::rename(dir.join(a), dir.join(b)).unwrap(); }
                else if let Some(x) = l.strip_prefix("rm ") && now.is_none() { std::fs::remove_file(dir.join(x)).unwrap(); }
                else if let Some(x) = l.strip_prefix("$ git ") { put(&mut now, &mut text); own = true; git(&dir, &x.split_whitespace().collect::<Vec<_>>(), who, when); }
                else if now.is_some() { text.push_str(l); text.push('\n'); }
            }
            put(&mut now, &mut text);
            if own && git(&root, &["status", "--porcelain"], who, when).is_empty() { continue }
            git(&root, &["add", "-A"], who, when);
            git(&root, &["commit", "-q", "--allow-empty", "-m", &format!("{}/{message}", c.name)], who, when);
        }
    }
    vec![root]
}

/// `touched`: the commits that changed a function, `asked`: the same by the
/// query language, `file`: those that changed a file, `blame`: whose lines a
/// function has.
pub fn of(root: &Path) -> Facts {
    let ap = &facts::open(root);
    let (g, mut out) = (ap.code_graph().unwrap(), Facts::new());
    let said = |answers: Vec<String>| Said { answers: answers.into_iter().map(|a| a.replace(' ', "_")).collect(), certain: true, call: false };
    for (_, n) in g.symbols().filter(|(_, n)| SymbolKind::parse(n.sub()).is_some_and(|k| k.is_callable())) {
        let (at, id) = (format!("{}:{}", n.path(), n.name()), format!("{}#{}", n.path(), n.qname()));
        // Which of several of one name is meant cannot be said by it.
        if g.symbols().filter(|(_, m)| m.path() == n.path() && m.qname() == n.qname()).count() > 1 { continue }
        let v = ap.history().symbol(&id, 1000).unwrap();
        out.insert(("touched".into(), at.clone()), said(v.into_iter().map(|r| r.commit.summary).collect()));
        let b = ap.history().blame(&id).unwrap();
        out.insert(("blame".into(), at.clone()), said(b.authors.into_iter().map(|a| format!("{}={}", a.author, a.lines)).collect()));
        out.insert(("asked".into(), at), said(ask(ap, &format!("find commits c where c touches \"{id}\" show c.message"))));
    }
    let root = ap.root();
    for l in git(root, &["log", "--no-merges", "--format=%H %P|%s"], "Zoe", 0).lines() {
        let (h, subject) = l.split_once('|').unwrap();
        let Some((h, _)) = h.split_once(' ').filter(|p| !p.1.is_empty()) else { continue };
        let changes = ap.history().diff(&format!("{h}^"), Some(h), false).unwrap();
        for c in changes.iter().filter(|c| c.kind == "file") { out.insert(("diff".into(), format!("{subject}:{}:file", c.path).replace(' ', "_")), said(vec![c.change.clone()])); }
        for c in changes.into_iter().filter(|c| SymbolKind::parse(&c.kind).is_some_and(|k| k.is_callable())) {
            out.entry(("diff".into(), format!("{subject}:{}:{}", c.path, c.name.rsplit('.').next().unwrap_or("")).replace(' ', "_"))).or_insert(said(vec![])).answers.insert(c.change);
        }
    }
    for (_, n) in g.files() { out.insert(("file".into(), n.path().into()), said(ask(ap, &format!("find commits c where c touches \"{}\" show c.message", n.path())))); }
    out
}
fn ask(ap: &Aperture, q: &str) -> Vec<String> {
    let r = ap.analyze("ask", serde_json::json!({ "query": q, "limit": 1000 }).as_object().unwrap()).unwrap_or_else(|e| panic!("{q}: {e}"));
    let Shape::Table { rows, .. } = r.shape else { return vec![] };
    rows.iter().map(|r| r[0].as_str().unwrap_or_default().to_string()).collect()
}
