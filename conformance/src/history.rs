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
/// function has, `rebound`: names in a
/// function that mean something else since it moved, `offered`: whether a function that a commit took from its file or class
/// can still be called, `behind`: where a call was left that no longer fits, `imports`: files that a
/// script came to import or no longer does, `declared`: how a function is
/// declared now, `lost`: whether it lost its last use, or has none yet.
pub fn of(root: &Path) -> Facts {
    let ap = &facts::open(root);
    let (g, mut out) = (ap.code_graph().unwrap(), Facts::new());
    let said = |answers: Vec<String>| Said { answers: answers.into_iter().map(|a| a.replace(' ', "_")).collect(), certain: true, call: false };
    for (_, n) in g.symbols().filter(|(_, n)| SymbolKind::parse(n.sub()).is_some_and(|k| k.is_callable())) {
        let (at, mut id) = (format!("{}:{}", n.path(), n.name()), format!("{}#{}", n.path(), n.qname()));
        // Which of several of one name is meant cannot be said by it.
        let same: Vec<_> = g.symbols().filter(|(_, m)| m.path() == n.path() && m.qname() == n.qname()).collect();
        if same.iter().filter(|(_, m)| SymbolKind::parse(m.sub()).is_some_and(|k| k.is_callable())).count() > 1 { continue }
        let mut one = format!("\"{id}\"");
        if same.len() > 1 { (id, one) = (format!("{}:{}", n.path(), n.line), format!("(functions g where g.path = \"{}\" and g.name = \"{}\")", n.path(), n.name())); }
        let v = ap.history().symbol(&id, 1000).unwrap();
        out.insert(("touched".into(), at.clone()), said(v.into_iter().map(|r| r.commit.summary).collect()));
        let b = ap.history().blame(&id).unwrap();
        out.insert(("blame".into(), at.clone()), said(b.authors.into_iter().map(|a| format!("{}={}", a.author, a.lines)).collect()));
        out.insert(("asked".into(), at), said(ask(ap, &format!("find commits c where c touches {one} show c.message"))));
    }
    let root = ap.root();
    for l in git(root, &["log", "--no-merges", "--format=%H %P|%s"], "Zoe", 0).lines() {
        let (h, subject) = l.split_once('|').unwrap();
        let Some((h, _)) = h.split_once(' ').filter(|p| !p.1.is_empty()) else { continue };
        let changes = ap.history().diff(&format!("{h}^"), Some(h), false).unwrap();
        for c in changes.iter().filter(|c| c.kind == "file") { out.insert(("diff".into(), format!("{subject}:{}:file", c.path).replace(' ', "_")), said(vec![c.change.clone()])); }
        // Functions that a commit took from a Python file: can users still call them?
        let lost: Vec<_> = changes.iter().filter(|c| c.change == "removed" && c.path.ends_with(".py")).collect();
        if !lost.is_empty() {
            let r = ap.analyze("api-changes", serde_json::json!({ "from": format!("{h}^"), "to": h, "limit": 1000 }).as_object().unwrap()).unwrap();
            let Shape::Findings { items } = r.shape else { panic!() };
            for c in lost {
                let found = items.iter().find(|i| i.rule == "api-removed" && i.at.path == c.path && i.message.split(' ').nth(1) == Some(&*c.name));
                out.insert(("offered".into(), format!("{subject}:{}:{}", c.path, c.name).replace(' ', "_")), Said { certain: found.is_none_or(|i| i.severity == Severity::Error), ..said(vec![if found.is_some() { "gone" } else { "still" }.into()]) });
            }
        }
        // Go functions whose callers in other files were left behind.
        let lost: Vec<_> = changes.iter().filter(|c| matches!(&*c.change, "signature" | "removed") && c.path.ends_with(".go")).collect();
        if !lost.is_empty() {
            let r = ap.analyze("api-changes", serde_json::json!({ "from": format!("{h}^"), "to": h, "limit": 1000 }).as_object().unwrap()).unwrap();
            let Shape::Findings { items } = r.shape else { panic!() };
            for c in lost {
                let found = items.iter().filter(|i| i.at.path == c.path && i.severity == Severity::Error && i.message.split(' ').take(2).any(|w| w == c.name)).find_map(|i| i.message.split("such as ").nth(1)?.split([' ', ';', ',']).next());
                if let Some(found) = found { out.insert(("behind".into(), format!("{subject}:{}:{}", c.path, c.name.rsplit('.').next().unwrap_or("")).replace(' ', "_")), said(vec![found.into()])); }
            }
        }
        let of = |id: &str| ap.analyze(id, serde_json::json!({ "from": format!("{h}^"), "to": h, "limit": 1000 }).as_object().unwrap()).unwrap().shape;
        // Imports that a script gained and lost.
        if changes.iter().any(|c| c.path.ends_with(".ts")) {
            let Shape::Table { rows, .. } = of("imports-changed") else { panic!() };
            for r in rows { let c = |i: usize| r[i].as_str().unwrap_or(""); out.entry(("imports".into(), format!("{subject}:{}", c(1).rsplit_once(':').unwrap().0).replace(' ', "_"))).or_insert(said(vec![])).answers.insert(format!("{}={}", c(0), c(2))); }
        }
        // How a function that others call is declared now.
        if changes.iter().any(|c| c.path.ends_with(".rs") && c.change == "signature") {
            let Shape::Findings { items } = of("api-changes") else { panic!() };
            for i in items.iter().filter(|i| i.rule == "api-signature") {
                let (name, rest) = i.message.split_once(" changed from `").unwrap();
                let now = rest.split_once("` to `").unwrap().1.split('`').next().unwrap();
                out.insert(("declared".into(), format!("{subject}:{}:{name}", i.at.path).replace(' ', "_")), said(vec![now.replace("pub ", "").split_whitespace().collect()]));
            }
        }
        // What nothing uses any more, or not yet.
        if changes.iter().any(|c| c.path.ends_with(".py")) {
            let Shape::Findings { items } = of("lost-uses") else { panic!() };
            for i in items { out.insert(("lost".into(), format!("{subject}:{}:{}", i.at.path, i.message.split(' ').nth(1).unwrap()).replace(' ', "_")), said(vec![match &*i.rule { "lost-last-use" => "last", "only-tests-use" => "tests", "added-for-tests" => "new_for_tests", "only-leftovers-use" => "along", _ => "new" }.into()])); }
        }
        // Moved, and what it uses is no longer the same.
        for c in changes.iter().filter(|c| c.change == "moved" && c.kind == "function" && c.path.ends_with(".py")) {
            let names: Vec<String> = c.rebound.iter().map(|x| x.split(':').next().unwrap_or("").to_string()).collect();
            if !names.is_empty() { out.insert(("rebound".into(), format!("{subject}:{}:{}", c.path, c.name).replace(' ', "_")), said(names)); }
        }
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
