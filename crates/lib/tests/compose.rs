//! Reports and scores are put together from parts that do not know each other.
//! The parts here are written as an outsider would: against the ports alone.
mod common;
use aperture_lib::model::*;
use aperture_lib::module_api::toml_value::Config;
use aperture_lib::module_api::*;
use aperture_lib::{Aperture, engine::Modules, memory_stores, modules};
use common::*;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

/// Returns the same finding on line 1 of every file.
struct Everywhere { id: &'static str, part_of: &'static str }
impl Analysis for Everywhere {
    fn manifest(&self) -> Manifest { Manifest::new(self.id, "Is there a line?").param("level", "how loud", 1u64).part_of(self.part_of) }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> {
        let items = cx.files.paths().into_iter().map(|path| Finding::new(self.id, Severity::Note, Location::of(path, 1), format!("level {}", cx.params.usize("level")), ""));
        Ok(Report::findings("Everywhere", items, 100))
    }
}
struct Broken;
impl Analysis for Broken {
    fn manifest(&self) -> Manifest { Manifest::new("broken", "Never works").part_of("problems") }
    fn run(&self, _: &AnalysisContext) -> Result<Report> { Err(Error::invalid("out of order")) }
}
/// Only `b.ts` is dangerous.
struct Named;
impl FileSignal for Named {
    fn info(&self) -> SignalInfo { SignalInfo::new("named", "is it b?", None) }
    fn measure(&self, _: &AnalysisContext, _: &Past, files: &[FileSubject]) -> Result<Vec<f64>> { Ok(files.iter().map(|f| (f.node.path() == "b.ts") as u8 as f64).collect()) }
}
impl ChangeSignal for Named {
    fn info(&self) -> SignalInfo { SignalInfo::new("named", "touches b?", None) }
    fn measure(&self, _: &AnalysisContext, c: &[Candidate]) -> Result<Vec<f64>> { Ok(c.iter().map(|c| c.sizes.iter().any(|l| l.path == "b.ts") as u8 as f64).collect()) }
}

fn start(root: &Path) {
    let body = |n: u32| format!("export function a(x: number) {{\n  return x + {n};\n}}\n");
    write(root, &[("a.ts", &body(0)), ("b.ts", "export const b = 0;\n")]);
    git(root, &["init", "-q"]);
    commit(root, "start");
    for i in 1..60 { write(root, &[("a.ts", &body(i))]); if i % 10 == 0 { write(root, &[("b.ts", &format!("export const b = {i};\n"))]); } commit(root, &format!("step {i}")); }
    write(root, &[("b.ts", "export const b = 100; // TODO: explain\n")]);
}
fn with(root: &Path, toml: &str, change: impl FnOnce(&mut Modules)) -> Result<Aperture> {
    let mut m = modules();
    change(&mut m);
    write(root, &[("aperture.toml", toml)]);
    let c: Config = aperture_lib::read_config(root)?;
    let a = Aperture::with(root, c, m, memory_stores(root))?;
    a.refresh()?;
    Ok(a)
}
fn plain(root: &Path, toml: &str) -> Result<Aperture> { with(root, toml, |_| {}) }
fn run(a: &Aperture, id: &str, p: Value) -> Report { a.analyze(id, p.as_object().unwrap()).unwrap_or_else(|e| panic!("{id}: {e}")) }
fn sections(r: Report) -> Vec<Report> { match r.shape { Shape::Sections { sections } => sections, s => panic!("{s:?}") } }
fn titles(r: Report) -> Vec<String> { sections(r).into_iter().map(|r| r.title).collect() }
fn rules(r: &Report) -> Vec<(String, String)> { match &r.shape { Shape::Findings { items } => items.iter().map(|i| (i.rule.clone(), i.at.path.clone())).collect(), s => panic!("{s:?}") } }
fn ranked(r: &Report) -> Vec<(String, f64)> { match &r.shape { Shape::Ranking { items, .. } => items.iter().map(|i| (i.label.clone(), i.value)).collect(), s => panic!("{s:?}") } }
fn s(a: &str, b: &str) -> (String, String) { (a.into(), b.into()) }

#[test]
fn outsiders_join_every_report_by_registering() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    start(root);
    let a = with(root, "[compose.risk]\nparts = [\"named\", \"changes\"]\n[compose.risk.weights]\nchanges = 0\nnamed = 1\n[compose.change-risk]\nparts = [\"named\"]\n[defaults.mine]\nlevel = 7\n", |m| {
        m.analyses.push(Arc::new(Everywhere { id: "mine", part_of: "problems" }));
        m.analyses.push(Arc::new(Everywhere { id: "my-smell", part_of: "smells" }));
        m.analyses.push(Arc::new(Broken));
        m.file_signals.push(Arc::new(Named));
        m.change_signals.push(Arc::new(Named));
    }).unwrap();
    // The check knows nothing of changes, yet only the changed line counts;
    // and one that cannot run is no silent success.
    let r = sections(run(&a, "review", json!({})));
    let problems = r.iter().find(|r| r.title.starts_with("Problems")).unwrap();
    assert_eq!(rules(problems), [s("part-failed", ""), s("mine", "b.ts"), s("todo", "b.ts")]);
    let Shape::Findings { items } = &problems.shape else { panic!() };
    assert!(items[0].message.contains("broken") && items[0].message.contains("out of order") && items[1].message == "level 7");
    assert!(rules(&run(&a, "smells", json!({}))).contains(&s("my-smell", "a.ts")));
    // a.ts changes ten times as often and is complex, but here only `named` counts.
    let risk = run(&a, "risk", json!({}));
    assert_eq!(ranked(&risk), [("b.ts".to_string(), 0.75), ("a.ts".into(), 0.25)]);
    let Shape::Ranking { items, .. } = &risk.shape else { panic!() };
    assert_eq!((&items[0].extra["named"], &items[0].extra["changes"]), (&json!(1), &json!(6)));
    let Shape::Table { rows, .. } = run(&a, "change-risk", json!({})).shape else { panic!() };
    assert_eq!((rows.len(), &rows[0][0], &rows[0][1]), (1, &json!("named"), &json!(1)));
    let past = ranked(&run(&a, "change-risk", json!({ "view": "commits" })));
    assert_eq!(past.len(), 30);
    assert!(past[..3].iter().all(|c| ["step 30", "step 40", "step 50"].contains(&c.0.as_str())), "{past:?}");
}

#[test]
fn a_project_chooses_the_parts() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    start(root);
    let nothing = |r: &Report| r.notes.iter().find(|n| n.starts_with("Nothing in: ")).cloned().unwrap_or_default();
    let all = run(&plain(root, "").unwrap(), "review", json!({}));
    // Parts with nothing to say share a line.
    for t in ["Before and after", "Tests to run"] { assert!(nothing(&all).contains(t), "{:?}", all.notes); }
    let usual = titles(all);
    assert_eq!(usual, ["Risk", "Changed symbols, most depended on first", "Changes to what others can use", "Problems on the changed lines", "Other files this reaches", "Changed without a test", "Usually changed together, but not this time"]);
    // Exactly these; also from elsewhere, in this order.
    let a = plain(root, "[compose.review]\nparts = [\"markers\", \"change-risk\"]\n").unwrap();
    assert_eq!(titles(run(&a, "review", json!({})))[1], "Risk");
    // More and fewer, one level down as well.
    let a = plain(root, "[compose.review]\nadd = [\"inventory\"]\noff = [\"change-risk\", \"left-out\"]\n[compose.problems]\noff = [\"markers\"]\n").unwrap();
    let r = run(&a, "review", json!({}));
    assert!(nothing(&r).contains("Problems on the changed lines"), "{:?}", r.notes);
    let r = titles(r);
    assert_eq!(r[0], "Changed symbols, most depended on first");
    assert!(r.len() == usual.len() - 2 && !r.iter().any(|t| t == "Risk" || t.starts_with("Usually")), "{r:?}");
    // A report of its own, listed like any other.
    let a = plain(root, "[compose.monday]\nquestion = \"What should we look at this week?\"\nparts = [\"risk\", \"smells\", \"problems\", \"nothing\"]\n").unwrap();
    assert!(a.analyses().iter().any(|m| m.id == "monday" && m.question.contains("this week")));
    let r = sections(run(&a, "monday", json!({ "limit": 1 })));
    assert_eq!(r.len(), 4);
    assert_eq!(ranked(&r[0]).len(), 1);
    assert_eq!(rules(&r[3]), [s("part-failed", "")]);
    // Tests and fixes by the project's own conventions.
    let a = plain(root, "[tests]\npaths = [\"b.ts\"]\n[history]\nfix_words = [\"step\"]\n").unwrap();
    let r = run(&a, "risk", json!({}));
    assert_eq!(ranked(&r).len(), 1);
    let Shape::Ranking { items, .. } = &r.shape else { panic!() };
    assert_eq!(items[0].extra["fixes"], 59);
}

#[test]
fn any_analysis_can_be_a_signal() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    start(root);
    let toml = "[[signal]]\nid = \"busy\"\nof = \"file\"\nanalysis = \"hotspots\"\nweight = 1\n[[signal]]\nid = \"busy\"\nof = \"change\"\nanalysis = \"hotspots\"\nweight = 1\ncombine = \"sum\"\n[compose.risk.weights]\nrecent_changes = 0\nlines = 0\n[compose.change-risk]\nparts = [\"busy\"]\n";
    let a = plain(root, toml).unwrap();
    let r = run(&a, "risk", json!({}));
    let Shape::Ranking { items, .. } = &r.shape else { panic!() };
    let hot = ranked(&run(&a, "hotspots", json!({})));
    assert_eq!((items[0].label.as_str(), items[0].extra["busy"].as_f64().unwrap()), ("a.ts", hot[0].1));
    // A change counts by the files it touches.
    let past = run(&a, "change-risk", json!({ "view": "commits" }));
    let Shape::Ranking { items, .. } = &past.shape else { panic!() };
    let by = |t: &str| items.iter().find(|i| i.label == t).unwrap().extra["busy"].as_f64().unwrap();
    assert!((by("step 40") - hot.iter().map(|h| h.1).sum::<f64>()).abs() < 0.01 && by("step 41") == hot[0].1);
    let Shape::Table { rows, .. } = run(&a, "signals", json!({})).shape else { panic!() };
    assert!(rows.iter().any(|r| r[0] == "risk" && r[1] == "busy" && r[2] == "1") && rows.iter().any(|r| r[0] == "risk" && r[1] == "changes" && r[2] == "shown") && rows.iter().any(|r| r[0] == "change-risk" && r[1] == "directories" && r[2] == "off"));
}

#[test]
fn any_analysis_can_be_a_word_of_queries() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    start(root);
    let fact = |more: &str| format!("[[fact]]\nword = \"heat\"\nof = \"file\"\ntype = \"number\"\nanalysis = \"hotspots\"\n{more}");
    let ask = |a: &aperture_lib::Aperture, q: &str| a.analyze("ask", json!({ "query": q }).as_object().unwrap()).map(|r| { let Shape::Table { rows, .. } = r.shape else { panic!() }; (rows, r.notes) });
    let a = plain(root, &fact("otherwise = -1\n")).unwrap();
    let mut hot: Vec<(String, i64)> = ranked(&run(&a, "hotspots", json!({}))).into_iter().map(|h| (h.0, h.1.round() as i64)).collect();
    hot.sort();
    let (rows, _) = ask(&a, "find files f where f.heat >= 0 show f.path, f.heat sort by f.path asc").unwrap();
    assert_eq!(rows.iter().map(|r| (r[0].as_str().unwrap().to_string(), r[1].as_i64().unwrap())).collect::<Vec<_>>(), hot);
    // What is not listed has the value that was given, or an unknown one.
    let left = ask(&a, "find files f where f.heat = -1 show f.path").unwrap().0.len();
    assert!(left > 0);
    let (rows, notes) = ask(&plain(root, &fact("")).unwrap(), "find files f where f.heat = -1 show f.path").unwrap();
    assert!(rows.len() == left && rows.iter().all(|r| r[1] == "possibly") && !notes.is_empty(), "{rows:?}");
    // Rules can use it, and older versions refuse it.
    let rule = "[[rule]]\nid = \"hot\"\nmessage = \"$f\"\nquery = \"find files f where f.heat >= 0\"\n";
    let Shape::Findings { items } = run(&plain(root, &(fact("otherwise = -1\n") + rule)).unwrap(), "query-rules", json!({})).shape else { panic!() };
    assert_eq!(items.len(), hot.len());
    let e = ask(&a, "find files f at \"HEAD~1\" where f.heat > 1").unwrap_err().to_string();
    assert!(e.contains("[[fact]] heat") && e.contains("as it is now"), "{e}");
    let query = fact("").replace("hotspots", "ask");
    assert!(ask(&plain(root, &query).unwrap(), "find files f where f.heat > 1").unwrap_err().to_string().contains("contains itself"));
}

#[test]
fn mistakes_are_named() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    start(root);
    let bad = |toml: &str, says: &str| { let e = plain(root, toml).err().unwrap_or_else(|| panic!("accepted: {toml}")).to_string(); assert!(e.contains(says), "{e}"); };
    bad("[compose.reviw]\noff = [\"markers\"]\n", "reviw");
    bad("[defaults.nothing]\nx = 1\n", "nothing");
    bad("[[signal]]\nid = \"x\"\nof = \"fil\"\nanalysis = \"risk\"\n", "file or change");
    bad("[[signal]]\nid = \"changes\"\nof = \"file\"\nanalysis = \"risk\"\n", "exists");
    let fact = |word: &str, of: &str, sort: &str| format!("[[fact]]\nword = \"{word}\"\nof = \"{of}\"\ntype = \"{sort}\"\nanalysis = \"hotspots\"\n");
    for w in ["lines", "calls", "files", "where", "risk"] { bad(&fact(w, "file", "number"), "has this word already"); }
    bad(&fact("heat", "file", "number").repeat(2), "has this word already");
    bad(&fact("Heat", "file", "number"), "small letters");
    bad(&fact("heat", "commit", "number"), "file or function");
    bad(&fact("heat", "file", "float"), "number or text");
    bad(&(fact("heat", "file", "number") + "otherwise = \"x\"\n"), "not a number");
    bad("[tests]\npaths = [\"a[\"]\n", "[tests]");
    let fails = |toml: &str, id: &str, says: &str| { let e = plain(root, toml).unwrap().analyze(id, &Default::default()).unwrap_err().to_string(); assert!(e.contains(says), "{e}"); };
    fails("[compose.risk.weights]\nchanges = -1\n", "risk", "zero or more");
    fails("[compose.risk.weights]\nrecent_changes = 0\nlines = 0\n", "risk", "above zero");
    fails("[defaults.risk]\nlimits = 1\n", "risk", "no parameter `limits`");
    // One bad signal does not take the others with it, but it is not hidden.
    let signal = |a: &str| format!("[[signal]]\nid = \"x\"\nof = \"file\"\nweight = 1\nanalysis = \"{a}\"\n");
    let good = ranked(&run(&plain(root, "").unwrap(), "risk", json!({})));
    for (toml, says) in [(signal("risk"), "contains itself"), (signal("markers"), "ranking"), (signal("nothing"), "no analysis `nothing`"), ("[compose.risk.weights]\nchangs = 1\n".into(), "no signal `changs`")] {
        let r = run(&plain(root, &toml).unwrap(), "risk", json!({}));
        assert!(r.notes.iter().any(|n| n.contains(says)) && ranked(&r) == good, "{:?}", r.notes);
    }
    fails(&(signal("nothing") + "[compose.risk.weights]\nrecent_changes = 0\nlines = 0\n"), "risk", "no analysis `nothing`");
    // A report inside itself is one failed part, not an endless loop.
    let r = sections(run(&plain(root, "[compose.a]\nparts = [\"b\", \"markers\"]\n[compose.b]\nparts = [\"a\"]\n").unwrap(), "a", json!({})));
    assert_eq!(rules(&sections(r[0].clone())[0]), [s("part-failed", "")]);
    assert_eq!(r.len(), 2);
}

/// Reports work with whatever is there, down to nothing.
#[test]
fn every_part_can_be_missing() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    start(root);
    let all: Vec<String> = modules().analyses.iter().map(|a| a.manifest()).filter(|m| !m.part_of.is_empty()).map(|m| m.id).collect();
    assert!(all.len() > 15, "{all:?}");
    for gone in &all {
        let a = with(root, "", |m| m.analyses.retain(|a| a.manifest().id != *gone)).unwrap();
        for r in ["review", "problems", "smells"] { if r != gone { let t = format!("{:?}", run(&a, r, json!({}))); assert!(!t.contains("part-failed"), "{r} without {gone}: {t}"); } }
    }
    let a = with(root, "", |m| m.analyses.retain(|a| a.manifest().part_of.is_empty())).unwrap();
    assert!(sections(run(&a, "review", json!({}))).is_empty());
}

#[test]
fn a_broken_rule_leaves_the_others_running() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    start(root);
    let rule = |id: &str, what: &str| format!("[[rule]]\nid = \"{id}\"\nmessage = \"m\"\nseverity = \"warning\"\n{what}\n");
    let good = [rule("q", "query = 'find functions f where f.lines > 0'"), rule("p", "language = \"typescript\"\npattern = 'x'")].concat();
    let found = |text: &str, of: &str| rules(&run(&plain(root, text).unwrap(), of, json!({})));
    let bad = [rule("bad-q", "query = 'files that sing'"), rule("bad-p", "language = \"typescript\"\npattern = '((('")].concat();
    for of in ["query-rules", "pattern-rules"] {
        let (alone, both) = (found(&good, of), found(&[bad.clone(), good.clone()].concat(), of));
        assert_eq!(both.iter().filter(|r| r.0 != "part-failed").collect::<Vec<_>>(), alone.iter().collect::<Vec<_>>(), "{of}");
        assert_eq!(both.len(), alone.len() + 1, "{of}: {both:?}");
    }
    assert!(!found(&good, "query-rules").is_empty());
}
