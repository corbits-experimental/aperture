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

#[test]
fn co_change_pairs_are_queryable_in_both_directions_and_rules() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    start(root);
    let config = r#"
[[relation]]
word = "accompanies"
from = "file"
to = "file"
analysis = "co-change"
source = "file"
target = "partner"
params = { view = "pairs", min_together = 3, hidden = true }

[[rule]]
id = "partner"
message = "$f"
query = 'find files f where f accompanies "a.ts"'
"#;
    let a = plain(root, config).unwrap();
    let pairs = "find files f, files g where f accompanies g and f.path < g.path show f.path, g.path";
    let Shape::Table { rows, .. } = run(&a, "ask", json!({ "query": pairs })).shape else { panic!() };
    assert_eq!(json!(rows), json!([["a.ts", "b.ts"]]));
    for (file, partner) in [("a.ts", "b.ts"), ("b.ts", "a.ts")] {
        let query = format!("find files f where f accompanies \"{file}\" show f.path");
        let Shape::Table { rows, .. } = run(&a, "ask", json!({ "query": query })).shape else { panic!() };
        assert_eq!(json!(rows), json!([[partner]]));
    }
    let Shape::Findings { items } = run(&a, "query-rules", json!({})).shape else { panic!() };
    assert_eq!(items.len(), 1);
    let q = "find files f where nothing accompanies f";
    for (old, new, query, message) in [
        ("partner\"", "missing\"", q, "column `missing`"),
        ("min_together = 3", "limit = 0", q, "incomplete table"),
        ("pairs", "ranking", q, "expected a table"),
        ("to = \"file\"", "to = \"function\"", "find functions f where nothing accompanies f", "symbol id"),
        ("pairs", "pairs", "find files f at \"HEAD~1\" where nothing accompanies f", "as it is now"),
    ] {
        let a = plain(root, &config.replace(old, new)).unwrap();
        let e = a.analyze("ask", json!({ "query": query }).as_object().unwrap()).unwrap_err().to_string();
        assert!(e.contains(message), "{e}");
    }
    for invalid in [config.replace("accompanies", "calls"), config.replace("to = \"file\"", "to = \"what\""), config.replace("partner\"", "file\"")] {
        assert!(plain(root, &invalid).err().unwrap().to_string().contains("[[relation]]"));
    }
}

#[test]
fn native_and_derived_predicates() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    start(root);
    let a = plain(root, r#"
[[relation]]
word = "accompanies"
predicate = "history.co_change"
params = { min_together = 2, hidden = true }
[[fact]]
word = "mistakes"
predicate = "syntax.parse_errors"
[[derive]]
word = "partners"
query = "find files f, files g where f accompanies g"
count = true
"#).unwrap();
    let ask = |q:&str| {
        let Shape::Table {rows,..}=run(&a,"ask",json!({"query":q})).shape else {panic!()};
        json!(rows)
    };
    let Shape::Table{rows,..}=run(&a,"predicates",json!({"name":"history.co_change"})).shape else{panic!()};
    assert_eq!(rows.len(),1);
    assert_eq!(rows[0][2]["together"],6);
    assert_eq!(rows[0][4][0].as_str().unwrap().len(),40);
    assert_eq!(ask("find files f where f cochanges \"a.ts\" show f.path, f.mistakes, f.partners"),json!([["b.ts",0,1]]));
    assert_eq!(ask("derive touchedwith = find files f, files g where f cochanges g; derive busyfile = find files f where f.partners > 0; find files f where f.busyfile and f touchedwith \"b.ts\" show f.path"),json!([["a.ts"]]));
    assert_eq!(ask("find files f at \"HEAD~1\" where f.parse_errors = 0 show f.path sort by f.path asc"),json!([["a.ts"],["b.ts"]]));
    for q in ["derive looped = find files f where f.looped; find files f", "derive capped = find files f limit 1; find files f", "find files f at \"HEAD~1\" where f cochanges \"a.ts\""] {
        assert!(a.analyze("ask",json!({"query":q}).as_object().unwrap()).is_err(),"{q}");
    }
}

#[test]
fn language_predicates_retain_evidence() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    write(root,&[
        ("a.ts","export function a() {}\n"),
        ("b.ts","export {a} from './a';\n"),
        ("src/lib.rs","pub trait Paint { fn paint(&self); }\npub struct Wall;\nimpl Paint for Wall { fn paint(&self) {} }\n"),
    ]);
    let a=plain(root,"").unwrap();
    for (name,q,want) in [
        ("typescript.reexport","find files a, files b where a reexports b show a.path, b.path",json!([["b.ts","a.ts"]])),
        ("rust.trait_impl","find types a, types b where a implements_trait b show a.name, b.name",json!([["Wall","Paint"]])),
    ] {
        let Shape::Table{rows,..}=run(&a,"predicates",json!({"name":name})).shape else{panic!()};
        assert!(!rows.is_empty() && !rows[0][4].as_array().unwrap().is_empty(),"{name} {rows:?}");
        let Shape::Table{rows,..}=run(&a,"ask",json!({"query":q})).shape else{panic!()};
        assert_eq!(json!(rows),want);
    }
}

#[test]
fn file_projection_reuses_owners_and_survives_restart() {
    let d=tempfile::tempdir().unwrap();
    let root=d.path();
    let open=|| {
        let a=Aperture::open(root,aperture_lib::Options::default()).unwrap();
        a.refresh().unwrap();
        a
    };
    let inspect=|a:&Aperture,expected:&str| {
        let r=run(a,"predicates",json!({"name":"syntax.parse_errors"}));
        assert!(r.notes.iter().any(|s|s.contains(expected)),"{:?}",r.notes);
        let Shape::Table{rows,..}=r.shape else{panic!()};
        rows
    };
    write(root,&[("a.ts","const x = 1;\n"),("b.ts","const x = 1;\n")]);
    assert_eq!(inspect(&open(),"1 recomputed").len(),2);
    let a=open();
    assert_eq!(inspect(&a,"0 recomputed").len(),2);
    write(root,&[("b.ts","function broken( { \n")]);
    a.refresh().unwrap();
    let after=inspect(&a,"1 recomputed");
    assert!(after[1][1].as_i64().unwrap()>0);
    std::fs::rename(root.join("a.ts"),root.join("c.ts")).unwrap();
    std::fs::remove_file(root.join("b.ts")).unwrap();
    a.refresh().unwrap();
    let final_rows=inspect(&a,"0 recomputed");
    assert_eq!(final_rows.len(),1);
    assert_eq!(final_rows[0][0],json!(["c.ts"]));
    let clean=plain(root,"").unwrap();
    assert_eq!(inspect(&clean,"1 recomputed"),final_rows);
}

struct RankingInput {
    items: Vec<RankItem>,
    omitted: u64,
}
impl Analysis for RankingInput {
    fn manifest(&self) -> Manifest {Manifest::new("input","Test input")}
    fn run(&self,_:&AnalysisContext)->Result<Report>{
        let mut report=Report::ranking("Input","n",self.items.clone(),100);
        report.omitted=self.omitted;
        Ok(report)
    }
}

#[test]
fn ranking_coverage_identity_and_numbers() {
    let d=tempfile::tempdir().unwrap();
    let root=d.path();
    write(root,&[("a.ts","export const a = 1;\n"),("b.ts","export const b = 2;\n")]);
    let q="find files f where f.score > 0 show f.path, f.score sort by f.score asc";
    let ask=|items:Vec<(&str,Value)>,omitted:u64,otherwise:&str,q:&str| {
        let config=format!("[[fact]]\nword='score'\nof='file'\ntype='number'\nanalysis='input'\nfield='n'\n{otherwise}");
        let a=with(root,&config,|m|{
            let items=items.into_iter().map(|(p,v)|RankItem{label:p.into(),value:0.,at:Location::of(p,1),extra:[("n".into(),v)].into_iter().collect()}).collect();
            m.analyses.push(Arc::new(RankingInput{items,omitted}));
        }).unwrap();
        a.analyze("ask",json!({"query":q}).as_object().unwrap()).map(|r|{let Shape::Table{rows,..}=r.shape else{panic!()};json!(rows)})
    };
    for otherwise in ["","otherwise=0"] {
        assert!(ask(vec![],1,otherwise,q).unwrap_err().to_string().contains("omitted"));
    }
    let ok=("a.ts",json!(1.1));
    for (bad,why) in [(("stale.ts",json!(2)),"unresolved"),(("a.ts",json!(1.4)),"two values"),(("b.ts",json!(u64::MAX)),"range")] {
        for items in [vec![ok.clone(),bad.clone()],vec![bad,ok.clone()]] {
            let err=ask(items,0,"otherwise=0",q).unwrap_err().to_string();
            assert!(err.contains(why),"{err}");
        }
    }
    let n=1i64<<53;
    assert_eq!(ask(vec![("a.ts",json!(n+1)),("b.ts",json!(n)),("b.ts",json!(n))],0,"otherwise=0",q).unwrap(),json!([["b.ts",n],["a.ts",n+1]]));
    let grouped="find files f where f.score != 0 group by f.language show sum(f.score)";
    assert_eq!(ask(vec![("a.ts",json!(n+1)),("b.ts",json!(-2))],0,"otherwise=0",grouped).unwrap(),json!([[n-1]]));
    let negative="find files f where not f.score = 0 show f.path";
    assert_eq!(ask(vec![],0,"otherwise=0",negative).unwrap(),json!([]));
    let uncertain=ask(vec![],0,"",negative).unwrap();
    assert!(uncertain.as_array().unwrap().iter().all(|r|r[1]=="possibly"));
}

#[test]
fn historical_comparisons_never_start_a_current_only_producer() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Counting(Arc<AtomicUsize>);
    impl Analysis for Counting {
        fn manifest(&self)->Manifest {
            Manifest::new("measured","Counter").predicate(PredicateSchema::new("current.counter","counter",&["file"],Some(Scalar::Integer)))
        }
        fn run(&self,_:&AnalysisContext)->Result<Report> { unreachable!() }
        fn produce(&self,_:&AnalysisContext,_:&PredicateSchema)->Result<PredicateBatch> {
            self.0.fetch_add(1,Ordering::Relaxed);
            Ok(PredicateBatch::complete("all",vec![Assertion::new(vec!["a.ts".into()],1)]))
        }
    }
    let d=tempfile::tempdir().unwrap();
    let root=d.path();
    write(root,&[("a.ts","export const a = 1;\n")]);
    git(root,&["init","-q"]);
    commit(root,"base");
    let count=Arc::new(AtomicUsize::new(0));
    let a=with(root,"[[derive]]\nword='measuredhere'\nquery='find files f where f.counter > 0'\n",|m|m.analyses.push(Arc::new(Counting(count.clone())))).unwrap();
    for clause in ["at","gone since","new since"] {
        let query=format!("find files f {clause} \"HEAD\" where not f.measuredhere");
        let e=a.analyze("ask",json!({"query":query}).as_object().unwrap()).unwrap_err().to_string();
        assert!(e.contains("current.counter"),"{e}");
    }
    let quoted = "find files f at \"HEAD\" where f.path != \"counter\" show f.path";
    let Shape::Table { rows, .. } = run(&a,"ask",json!({"query":quoted})).shape else {panic!()};
    assert_eq!(rows[0][0],"a.ts");
    assert_eq!(count.load(Ordering::Relaxed),0);
    let r=run(&a,"ask",json!({"query":"find files f where f.measuredhere and f.counter = 1 show f.path"}));
    assert!(matches!(&r.shape,Shape::Table{rows,..} if rows.iter().any(|row| row[0]=="a.ts" && row.get(1).is_none_or(|x| x!="possibly"))),"{r:?}");
    assert_eq!(count.load(Ordering::Relaxed),1);
}

#[test]
fn adding_and_removing_edges_invalidates_negative_derivations() {
    let d=tempfile::tempdir().unwrap();
    let root=d.path();
    let without="export const b = 0;\n";
    write(root,&[("a.ts","export const a=1;\n"),("b.ts",without)]);
    let a=plain(root,"").unwrap();
    let negative=|| {
        let q="derive isolated = find files f where nothing reexports f; find files f where f.isolated and f.path = \"a.ts\" show f.path";
        let Shape::Table{rows,..}=run(&a,"ask",json!({"query":q})).shape else{panic!()};
        json!(rows)
    };
    assert_eq!(negative(),json!([["a.ts"]]));
    write(root,&[("b.ts","export {a} from './a';\n")]);
    a.refresh().unwrap();
    assert_eq!(negative(),json!([]));
    write(root,&[("b.ts",without)]);
    a.refresh().unwrap();
    assert_eq!(negative(),json!([["a.ts"]]));
}

#[test]
fn derived_partitions_follow_both_sides_of_a_join() {
    let d=tempfile::tempdir().unwrap();
    let root=d.path();
    write(root,&[("a.ts","export const a=1;\n"),("b.ts","export {a} from './a';\n"),("c.ts","export const c=2;\n")]);
    let open=|| {
        let a=Aperture::open(root,aperture_lib::Options::default()).unwrap();
        a.refresh().unwrap();
        a
    };
    let inspect=|a:&Aperture,query:&str,expected:&str| {
        let r=run(a,"ask",json!({"query":query,"explain":true}));
        assert!(r.notes.iter().any(|s|s.contains(expected)),"{query}: {:?}",r.notes);
        let Shape::Table{rows,..}=r.shape else{panic!()};
        json!(rows)
    };
    let q="derive exports_to = find files f, files g where f reexports g and f imports g and g.lines > 1; derive partners = count find files f, files g where f exports_to g; find files f where f.partners > 0 show f.path, f.partners";
    let neg="derive isolated = find files f where nothing reexports f; find files f where f.isolated show f.path sort by f.path asc";
    let cold="0 reused, 3 recomputed";
    let hot="3 reused, 0 recomputed";
    let edit="2 reused, 1 recomputed";
    {
        let a=open();
        assert_eq!(inspect(&a,q,cold),json!([]));
        assert_eq!(inspect(&a,neg,cold),json!([["b.ts"],["c.ts"]]));
    }
    let a=open();
    assert_eq!(inspect(&a,q,hot),json!([]));
    assert_eq!(inspect(&a,neg,hot),json!([["b.ts"],["c.ts"]]));
    write(root,&[("a.ts","export const a=1;\nexport const other=3;\n")]);
    a.refresh().unwrap();
    let updated=inspect(&a,q,edit);
    assert_eq!(updated,json!([["b.ts",1]]));
    let clean=Aperture::open(root,aperture_lib::Options{ephemeral:true,..Default::default()}).unwrap();
    clean.refresh().unwrap();
    assert_eq!(inspect(&clean,q,cold),updated);
    assert_eq!(inspect(&a,neg,hot),json!([["b.ts"],["c.ts"]]));
    write(root,&[("c.ts","export {a} from './b';\n")]);
    a.refresh().unwrap();
    assert_eq!(inspect(&a,neg,edit),json!([["c.ts"]]));
    std::fs::remove_file(root.join("b.ts")).unwrap();
    a.refresh().unwrap();
    assert_eq!(inspect(&a,neg,"1 removed"),json!([["a.ts"],["c.ts"]]));
    assert_eq!(inspect(&a,q,"1 removed"),json!([]));
}

/// Compare identical checked queries; exclude indexing from query timings.
#[test]
#[ignore = "release benchmark; generates 10,000 TypeScript files"]
fn benchmark_derived_partitions() {
    use std::time::Instant;
    let d=tempfile::tempdir().unwrap();
    let root=d.path();
    let pairs=std::env::var("APERTURE_BENCH_PAIRS").map_or(5000,|v|v.parse::<usize>().unwrap());
    for i in 0..pairs {
        std::fs::write(root.join(format!("a{i}.ts")), "export const a=1;\nexport const other=2;\n").unwrap();
        std::fs::write(root.join(format!("b{i}.ts")), format!("export {{a}} from './a{i}';\n")).unwrap();
    }
    let a=Aperture::open(root,aperture_lib::Options::default()).unwrap();
    a.refresh().unwrap();
    let q="derive partners = count find files f, files g where f reexports g and f imports g and g.lines > 1; find files f where f.partners > 0 show f.path, f.partners sort by f.path asc";
    let query=|materialize:bool| {
        let start=Instant::now();
        let r=run(&a,"ask",json!({"query":q,"explain":true,"limit":pairs*2,"materialize":materialize}));
        let elapsed=start.elapsed();
        let Shape::Table{rows,..}=r.shape else{panic!()};
        (elapsed,rows,r.notes.into_iter().find(|n|n.starts_with("derived.partners:")))
    };
    let (_,expected,_)=query(false);
    assert_eq!(expected.len(),pairs);
    let (cold,got,note)=query(true);
    assert_eq!(got,expected);
    eprintln!("cold: {cold:?} {note:?}");
    for materialize in [false,true] {
        let mut times=vec![];
        for _ in 0..7 {
            let (elapsed,got,stats)=query(materialize);
            if materialize {assert!(stats.unwrap().contains("resident graph, 0 shards read"));}
            assert_eq!(got,expected);
            times.push(elapsed);
        }
        times.sort();
        eprintln!("materialize={materialize} median: {:?}",times[3]);
    }
    write(root,&[("a0.ts","export const a=1;\n")]);
    a.refresh().unwrap();
    let (elapsed,got,note)=query(true);
    assert_eq!(got.len(),pairs-1);
    assert_eq!(got,query(false).1);
    let stats=note.as_ref().unwrap();
    assert!(stats.contains(&format!("{} reused, 1 recomputed",pairs*2-1)) && stats.contains("2 checked, 1 shard written, 0 shards read, 2 owners visited"),"{stats}");
    eprintln!("after refresh: {elapsed:?} {note:?}");
}

#[test]
fn changing_certainty_invalidates_counts_and_grouped_findings() {
    use std::sync::atomic::{AtomicBool,Ordering};
    struct Pairs(Arc<AtomicBool>);
    impl Analysis for Pairs {
        fn manifest(&self)->Manifest{
            Manifest::new("pairs","Test pairs").predicate(PredicateSchema::new("test.pairs","accompanies",&["file","file"],None))
        }
        fn snapshot_safe(&self,_:&str)->bool {true}
        fn run(&self,_:&AnalysisContext)->Result<Report>{unreachable!()}
        fn produce(&self,_:&AnalysisContext,_:&PredicateSchema)->Result<PredicateBatch>{
            let mut b=Assertion::new(vec!["a.ts".into(),"b.ts".into()],());
            b.certain=self.0.load(Ordering::Relaxed);
            Ok(PredicateBatch::complete("all",vec![b,Assertion::new(vec!["a.ts".into(),"c.ts".into()],())]))
        }
    }
    let d=tempfile::tempdir().unwrap();
    write(d.path(),&[("a.ts","export const a=1;\n"),("b.ts","export const b=2;\n"),("c.ts","export const c=3;\n")]);
    let certain=Arc::new(AtomicBool::new(false));
    let a=with(d.path(),"",|m|m.analyses.push(Arc::new(Pairs(certain.clone())))).unwrap();
    let query=|q:&str|{
        let Shape::Table{rows,..}=run(&a,"ask",json!({"query":q})).shape else{panic!()};
        json!(rows)
    };
    let count="derive partners = count find files f, files g where f accompanies g; find files f where f.partners > 1 show f.path";
    let grouped="derive nearpair = find files f, files g where f accompanies g; find files f, files g where f nearpair g group by f.path having sum(g.lines) > 1 show f.path, sum(g.lines), max(g.lines)";
    assert_eq!(query(count)[0][1],"possibly");
    let rows=query(grouped);
    assert_eq!(rows[0][3],"possibly","{rows}");
    let closure=|expected:&str|{
        let q="derive downstream = count find files f, files g where f accompanies+ g; find files f where f.downstream > 1 show f.path";
        let r=run(&a,"ask",json!({"query":q,"explain":true}));
        assert!(r.notes.iter().any(|n|n.starts_with("derived.downstream:")&&n.contains(expected)),"{:?}",r.notes);
        let Shape::Table{rows,..}=r.shape else{panic!()};
        json!(rows)
    };
    assert_eq!(closure("4 closure nodes")[0][1],"possibly");
    assert_eq!(closure("0 closure nodes")[0][1],"possibly");
    certain.store(true,Ordering::Relaxed);
    assert_eq!(closure("1 closure nodes"),json!([["a.ts"]]));
    assert_eq!(query(count),json!([["a.ts"]]));
    assert_eq!(query(grouped),json!([["a.ts",2,1]]));
}

#[test]
fn negative_target_dependency_survives_rename_restart_and_missed_refresh() {
    let d=tempfile::tempdir().unwrap();
    let root=d.path();
    write(root,&[
        ("first.ts","export {x} from './middle';\n"),
        ("middle.ts","export const x=1;\n"),
        ("last.ts","export const x=1;\n"),
    ]);
    let open=|| {
        let a=Aperture::open(root,aperture_lib::Options::default()).unwrap();
        a.refresh().unwrap();
        a
    };
    let q="derive leafpair = find files f, files g where f reexports g and not g reexports anything; find files f, files g where f leafpair g show f.path, g.path sort by f.path asc";
    let check=|a:&Aperture,expect:Value| {
        let ask=|materialize:bool|{
            let r=run(a,"ask",json!({"query":q,"materialize":materialize,"explain":true}));
            if materialize {assert!(r.notes.iter().any(|n|n.starts_with("derived.leafpair:")),"{:?}",r.notes);}
            let Shape::Table{rows,..}=r.shape else{panic!()};
            json!(rows)
        };
        assert_eq!(ask(true),expect);
        assert_eq!(ask(false),expect);
    };
    {
        let a=open();
        check(&a,json!([["first.ts","middle.ts"]]));
        write(root,&[("middle.ts","export {x} from './last';\n")]);
        a.refresh().unwrap();
        check(&a,json!([["middle.ts","last.ts"]]));
        std::fs::rename(root.join("last.ts"),root.join("renamed.ts")).unwrap();
        a.refresh().unwrap();
        write(root,&[("middle.ts","export {x} from './renamed';\n")]);
        a.refresh().unwrap();
        check(&a,json!([["middle.ts","renamed.ts"]]));
    }
    let a=open();
    check(&a,json!([["middle.ts","renamed.ts"]]));
    write(root,&[("middle.ts","export const x=1;\n")]);
    a.refresh().unwrap();
    check(&a,json!([["first.ts","middle.ts"]]));
}

#[test]
fn transitive_and_unbounded_derivations_match_clean_queries() {
    let d=tempfile::tempdir().unwrap();
    let root=d.path();
    write(root,&[
        ("a.ts","export {b} from './b';\n"),
        ("b.ts","export {c} from './c';\n"),
        ("c.ts","export const c=1;\n"),
        ("d.ts","export const d=1;\nexport const other=2;\n"),
    ]);
    let open=|| {
        let a=Aperture::open(root,aperture_lib::Options::default()).unwrap();
        a.refresh().unwrap();
        a
    };
    let closure="derive related = count find files f, files g where f reexports+ g; find files f where f.related >= 0 show f.path, f.related sort by f.path asc";
    let cycle="derive related = find files f where f reexports+ f; find files f where f.related show f.path sort by f.path asc";
    let compare="derive related = count find files f, files g where f.lines = g.lines; find files f where f.related >= 0 show f.path, f.related sort by f.path asc";
    let all="derive related = count find files f, files g; find files f where f.related >= 0 show f.path, f.related sort by f.path asc";
    let product="derive related = find files f, files g; find files f, files g where f related g and f.path = \"a.ts\" show g.path sort by g.path asc";
    let reverse="derive related = find files f, files g; find files g, files f where f related g and g.path = \"a.ts\" show f.path sort by f.path asc";
    let either="derive related = count find files f, files g where f reexports g or g.lines > 1; find files f where f.related >= 0 show f.path, f.related sort by f.path asc";
    let check=|a:&Aperture,q:&str,note:&str|{
        let ask=|materialize:bool|{
            let r=run(a,"ask",json!({"query":q,"materialize":materialize,"explain":true}));
            if materialize {assert!(r.notes.iter().any(|n|n.starts_with("derived.related:")&&n.contains(note)),"{q} expected {note}: {:?}",r.notes);}
            let Shape::Table{rows,..}=r.shape else{panic!()};
            json!(rows)
        };
        let got=ask(true);
        assert_eq!(got,ask(false),"{q}");
        got
    };
    {
        let a=open();
        assert_eq!(check(&a,closure,"4 recomputed")[0][1],2);
        check(&a,closure,"resident graph");
        assert_eq!(check(&a,cycle,"4 recomputed"),json!([]));
        assert_eq!(check(&a,compare,"4 recomputed")[0][1],3);
        for q in [product,reverse]{assert_eq!(check(&a,q,"Cartesian product").as_array().unwrap().len(),4);}
        assert_eq!(check(&a,all,"4 recomputed")[0][1],4);
        assert_eq!(check(&a,either,"4 recomputed")[0][1],2);
    }
    let a=open();
    for q in [closure,cycle,compare,all,either]{check(&a,q,"4 reused");}
    // Complete the cycle. d is disconnected and its answer stays valid.
    write(root,&[("c.ts","export {a} from './a';\n")]);
    a.refresh().unwrap();
    assert_eq!(check(&a,closure,"1 reused, 3 recomputed")[0][1],3);
    assert_eq!(check(&a,cycle,"1 reused, 3 recomputed"),json!([["a.ts"],["b.ts"],["c.ts"]]));
    check(&a,compare,"4 reused");
    check(&a,all,"4 reused");
    check(&a,either,"3 reused, 1 recomputed");
    // Remove a link from the middle, change the matching bucket and add an owner.
    write(root,&[("b.ts","export const b=2;\nexport const e=3;\n"),("e.ts","export const e=1;\n")]);
    a.refresh().unwrap();
    assert_eq!(check(&a,closure,"1 reused, 4 recomputed")[0][1],1);
    assert_eq!(check(&a,cycle,"1 reused, 4 recomputed"),json!([]));
    assert_eq!(check(&a,compare,"5 recomputed")[1][1],2);
    assert_eq!(check(&a,all,"5 recomputed")[0][1],5);
    check(&a,either,"5 recomputed");
}

#[test]
fn history_reuse_tracks_moving_windows_and_uncommitted_edges() {
    let d=tempfile::tempdir().unwrap();
    let root=d.path();
    git(root,&["init","-q"]);
    for i in 0..3 {
        write(root,&[("a.ts",&format!("export const a={i};\n")),("b.ts",&format!("export const b={i};\n"))]);
        commit(root,"pair");
    }
    let open=||{
        let a=Aperture::open(root,aperture_lib::Options::default()).unwrap();
        a.refresh().unwrap();
        a
    };
    let inspect=|a:&Aperture,cached:bool| {
        let r=run(a,"predicates",json!({"name":"history.co_change"}));
        assert_eq!(r.notes.iter().any(|n|n.contains("reused producer batch")),cached,"{:?}",r.notes);
        let Shape::Table{rows,..}=r.shape else{panic!()};
        json!(rows)
    };
    let first=inspect(&open(),false);
    assert_eq!(first[0][2]["together"],3);
    assert_eq!(first[0][2]["linked"],false);
    let a=open();
    assert_eq!(inspect(&a,true),first);
    write(root,&[("c.ts","export const c=1;\n")]);
    commit(root,"unrelated");
    a.refresh().unwrap();
    assert_eq!(inspect(&a,false),first);
    write(root,&[("b.ts","export {a} from './a';\n")]);
    a.refresh().unwrap();
    let linked=inspect(&a,false);
    assert_eq!(linked[0][2]["linked"],true);
    assert_eq!(linked[0][4],first[0][4]);
    write(root,&[("a.ts","export const a=4;\n")]);
    commit(root,"pair again");
    a.refresh().unwrap();
    let last=inspect(&a,false);
    assert_eq!(last[0][2]["together"],4);
    assert_ne!(last[0][4],first[0][4]);
    let clean=Aperture::open(root,aperture_lib::Options{ephemeral:true,..Default::default()}).unwrap();
    clean.refresh().unwrap();
    assert_eq!(last,inspect(&clean,false));
}

#[test]
fn sparse_reachability_stops_at_unchanged_components() {
    let dir=tempfile::tempdir().unwrap();
    let root=dir.path();
    // Two disconnected chains and a separate sink. Retargeting b's edge
    // invalidates a, but the unchanged suffix of the new chain is a boundary.
    for i in 0..64 {
        let source=if i%8==7 {format!("export const v{i}=1;\n")}else{format!("export * from './m{}';\n",i+1)};
        std::fs::write(root.join(format!("m{i}.ts")),source).unwrap();
    }
    let a=Aperture::open(root,aperture_lib::Options::default()).unwrap();
    let q="derive downstream = count find files f, files g where f reexports+ g; find files f where f.path = \"m0.ts\" show f.downstream";
    let check=|expected,work:&str|{
        a.refresh().unwrap();
        let ask=|materialize| {
            let r=run(&a,"ask",json!({"query":q,"materialize":materialize,"explain":true}));
            if materialize {assert!(r.notes.iter().any(|n|n.starts_with("derived.downstream:") && n.contains(work)),"{:?}",r.notes);}
            let Shape::Table{rows,..}=r.shape else{panic!()};
            json!(rows)
        };
        let result=ask(true);
        assert_eq!(result,ask(false));
        assert_eq!(result,json!([["m0.ts",expected]]));
    };
    check(7,"64 closure nodes");
    write(root,&[("m1.ts","export * from './m8';\n")]);
    check(9,"0 shards read, 4 owners visited, 4 closure nodes");
    write(root,&[("m9.ts","export * from './m0';\n")]);
    check(4,"0 shards read, 5 owners visited, 5 closure nodes");
    write(root,&[("m9.ts","export const stop=1;\n")]);
    check(3,"0 shards read, 4 owners visited, 4 closure nodes");
    std::fs::remove_file(root.join("m8.ts")).unwrap();
    check(1,"0 shards read");
}

#[test]
fn equality_refresh_limits_work_to_old_and_new_buckets() {
    let dir=tempfile::tempdir().unwrap();
    let root=dir.path();
    for i in 0..24 {
        let lines=match i {0|1=>1,2|3=>2,_=>3};
        std::fs::write(root.join(format!("m{i}.ts")), "export {};\n".repeat(lines)).unwrap();
    }
    let a=Aperture::open(root,aperture_lib::Options::default()).unwrap();
    let q="derive peers = count find files f, files g where f.lines = g.lines; find files f where f.peers > 0 show f.path, f.peers sort by f.path asc";
    let check=|expected,work:&str|{
        a.refresh().unwrap();
        let ask=|materialize|{
            let r=run(&a,"ask",json!({"query":q,"materialize":materialize,"explain":true}));
            if materialize {assert!(r.notes.iter().any(|n|n.starts_with("derived.peers:")&&n.contains(work)),"{:?}",r.notes);}
            let Shape::Table{rows,..}=r.shape else{panic!()};
            json!(rows)
        };
        let result=ask(true);
        assert_eq!(result,ask(false));
        assert_eq!(result[0][1],expected);
        // A retained query index must permit in-place patching.
        let graph=a.loaded().unwrap();
        assert_eq!(Arc::weak_count(&graph),0);
        assert_eq!(Arc::strong_count(&graph),2);
    };
    check(2,"24 owners visited");
    write(root,&[("m0.ts","export const one=1;\n")]);
    check(2,"0 shards read, 1 owners visited");
    write(root,&[("m0.ts","export const one=1;\nexport const two=2;\n")]);
    check(3,"0 shards read, 4 owners visited");
    std::fs::remove_file(root.join("m2.ts")).unwrap();
    check(2,"0 shards read, 2 owners visited");
}
