//! Questions about a small project with known answers.
#[path = "shop/mod.rs"]
mod shop;

use aperture_lib::model::*;
use aperture_lib::module_api::*;
use aperture_lib::{Aperture, Options};
use aperture_query::rules::Mode;
use aperture_lib::query_words as suppliers;
use aperture_query::vocabulary::{Setting, words};
use aperture_query::syntax::{parse, understand};
use aperture_query::{ask, fast};
use std::sync::{Arc, Mutex, OnceLock};

fn trial() -> Vec<(&'static str, String, Vec<&'static str>)> {
    include_str!("trial.txt").split("\n@ ").skip(1).map(|t| {
        let (name, body) = t.split_once('\n').unwrap();
        let (rows, query): (Vec<&str>, Vec<&str>) = body.lines().filter(|l| !l.is_empty()).partition(|l| l.starts_with(['>', '?', '!']));
        (name, query.join("\n"), rows)
    }).collect()
}
struct Shop { _dir: tempfile::TempDir, ap: Aperture }
fn project() -> &'static Shop {
    static SHOP: OnceLock<Shop> = OnceLock::new();
    SHOP.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        shop::build(dir.path());
        let ap = Aperture::open(dir.path(), Options { ephemeral: true, ..Default::default() }).unwrap();
        ap.refresh().unwrap();
        Shop { _dir: dir, ap }
    })
}
fn asked(q: &str) -> Result<Report> { project().ap.analyze("ask", serde_json::json!({ "query": q }).as_object().unwrap()) }
/// Rows as the file above writes them.
/// In plain words one gets the parts of the language they are about; pairs that stand there twice are said to.
#[test]
fn plain_words_and_pairs() {
    let r = serde_json::to_string(&asked("a data path through calls").unwrap()).unwrap();
    assert!(r.contains("About data paths"), "{r}");
    let twice = "find functions f, g where f.name = g.name and f != g";
    assert!(serde_json::to_string(&asked(twice).unwrap()).unwrap().contains("Each pair is here twice"));
    assert!(!serde_json::to_string(&asked(&format!("{twice} and f.path < g.path")).unwrap()).unwrap().contains("Each pair is here twice"));
}
/// An answer without rows says which condition is the reason, as far as one is.
#[test]
fn nothing_found_is_explained() {
    let notes = |q: &str| asked(q).unwrap().notes.join("\n");
    let all = asked("find functions f where f.lines >= 1").unwrap();
    let Shape::Table { rows, .. } = &all.shape else { panic!() };
    let n = rows.len() + all.omitted as usize;
    assert!(notes("find functions f where f.lines >= 1 and f.lines > 100000").contains(&format!("With one condition less there would be:\n- {n} without: f.lines > 100000")), "{}", notes("find functions f where f.lines >= 1 and f.lines > 100000"));
    let two = notes("find functions f where f.lines >= 1 and f.lines > 100000 and\n  not   f.lines >= 1");
    assert!(two.contains("Nothing at all fits:\n- f.lines > 100000\n- not f.lines >= 1"), "{two}");
    // There is nothing to choose from, or something was found.
    for q in ["find functions f where f.lines > 100000", "find functions f where f.lines >= 1 and f.lines < 100000"] { assert!(!notes(q).contains("without:") && !notes(q).contains("at all"), "{q}"); }
}
/// `*` is any text, in a path too.
#[test]
fn a_pattern_in_a_path_is_any_text() {
    let all = rows("find files f where f in \"src/db\"");
    assert!(!all.is_empty() && !all[0].starts_with('!'));
    for q in ["f.path like \"src/db/*\"", "f.path like \"*c/db/*\"", "f.path like \"src/**/db/*\""] { assert_eq!(rows(&format!("find files f where {q}")), all, "{q}"); }
    assert_eq!(rows("find files f where f.path like \"src/*.ts\""), rows("find files f where f in \"src\" and f.name like \"*.ts\""));
}
/// Unless a query says what to show, a commit comes with who and when.
#[test]
fn commits_say_who_and_when() {
    let columns = |q: &str| { let Shape::Table { columns, .. } = asked(q).unwrap().shape else { panic!() }; columns };
    assert_eq!(columns("find commits c limit 1"), ["c", "c.author", "c.date"]);
    assert_eq!(columns("find commits c limit 1 show c"), ["c"]);
    assert_eq!(columns("find functions f limit 1"), ["f"]);
}
fn rows(q: &str) -> Vec<String> {
    let r = match asked(q) { Ok(r) => r, Err(e) => return vec![format!("! {e}")] };
    let Shape::Table { columns, rows } = r.shape else { panic!() };
    let marked = columns.last().is_some_and(|c| c == "certain");
    rows.into_iter().map(|mut r| {
        let sure = !marked || r.pop().unwrap() == "yes";
        format!("{} {}", if sure { '>' } else { '?' }, r.iter().map(|v| v.as_str().map_or(v.to_string(), str::to_string)).collect::<Vec<_>>().join(" | "))
    }).collect()
}
#[test]
fn every_question_of_the_trial_has_its_answer() {
    let mut bad = vec![];
    for (name, query, want) in trial() {
        let mut got = rows(&query);
        let mut want: Vec<String> = want.iter().map(|s| s.to_string()).collect();
        // Order counts only where the query asks for one.
        if !query.contains("sort by") { got.sort(); want.sort(); }
        let same = if let [w] = &want[..] && let Some(w) = w.strip_prefix("! ") { got.len() == 1 && got[0].starts_with('!') && got[0].contains(w) } else { got == want };
        if !same { bad.push(format!("{name}\n{query}\ngot\n{}\nwant\n{}", got.join("\n"), want.join("\n"))); }
    }
    assert!(trial().len() > 50);
    assert!(bad.is_empty(), "{}", bad.join("\n\n"));
}

/// Whoever writes as it was once done is told the same question in our words.
#[test]
fn old_words_lead_to_the_same_answer() {
    let (new, w) = (trial(), words(&suppliers()));
    let (mut same, mut bad) = (0, vec![]);
    for t in include_str!("old.txt").split("\n@ ").skip(1) {
        let (name, q) = t.split_once('\n').unwrap();
        let (_, _, want) = new.iter().find(|n| n.0.split('(').next().unwrap().trim() == name).unwrap_or_else(|| panic!("{name}"));
        let Ok((x, old)) = understand(q, &w) else { println!("only explained: {name}"); continue };
        assert!(!old.is_empty() || parse(q, &w).is_ok(), "{name}");
        // What was `reached by` something once included that itself.
        if want.iter().any(|w| w.starts_with('!')) || name.starts_with("19.") { continue; }
        let (mut got, mut want) = (rows(&x.to_string()), want.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        if !q.contains("sort by") { got.sort(); want.sort(); }
        if got == want { same += 1 } else { bad.push(format!("{name}\n{x}\ngot\n{}\nwant\n{}", got.join("\n"), want.join("\n"))); }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n\n"));
    assert!(same > 45, "{same}");
}

/// Runs something with the facts of the shop.
type Work = Box<dyn FnOnce(&AnalysisContext) + Send>;
struct Lab(Mutex<Option<Work>>);
impl Analysis for Lab {
    fn manifest(&self) -> Manifest { Manifest::new("lab", "") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> { self.0.lock().unwrap().take().unwrap()(cx); Ok(Report::new("", Shape::Table { columns: vec![], rows: vec![] })) }
}
#[test]
fn both_engines_agree_on_real_questions() {
    let dir = tempfile::tempdir().unwrap();
    shop::build(dir.path());
    let mut m = aperture_lib::modules();
    m.analyses.push(Arc::new(Lab(Mutex::new(Some(Box::new(|cx| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        let all = suppliers();
        let s = Setting::new(cx, 1000, now, true).unwrap();
        let db = s.database(&all);
        let mut same = 0;
        for (name, query, want) in trial() {
            if want.iter().any(|w| w.starts_with('!')) { continue; }
            let q = ask::read(&query, &words(&all), now).unwrap();
            let quick = fast::run(&q.plan, &db).unwrap().rows;
            let rules = q.plan.rules(&|r| Ok(db.get(r)?.columns().len())).unwrap();
            let slow = rules.run(&db, Mode::New).unwrap_or_else(|e| panic!("{name}: {e}\n{rules}"));
            let sort = |mut v: Vec<(Vec<u32>, bool)>| { v.sort(); v };
            assert_eq!(sort(quick), sort(slow), "{name}\n{query}\n{rules}");
            same += 1;
        }
        assert!(same > 40, "{same}");
    }))))));
    let ap = Aperture::with(dir.path(), Default::default(), m, aperture_lib::memory_stores(dir.path())).unwrap();
    ap.refresh().unwrap();
    ap.analyze("lab", &Default::default()).unwrap();
}
#[test]
fn names_that_name_nothing_are_mistakes() {
    for (q, say) in [
        ("find functions f where f calls \"chargCard\"", "try: \"chargeCard\""),
        ("find files f where f in \"src/bd\"", "try: \"src/db\""),
        ("find files f where f imports \"client.ts\"", "try: \"src/cache/client.ts\""),
        ("find functions f where f changed since \"nowhere\"", "nowhere"),
        ("find files f where f.language = \"TypeScript\"", "try: \"typescript\""),
        ("find types t where t.kind = \"clas\"", "try: \"class\""),
        ("find commits c where c.author = \"An\"", "try: \"Ana\""),
        ("find commits c where c.author = \"an\"", "try: \"Ana\""),
        ("find commits c at \"v1.0\"", "history cannot be asked about at an old version"),
    ] { let e = asked(q).err().unwrap_or_else(|| panic!("{q}")).to_string(); assert!(e.contains(say), "{q}\n{e}"); }
}
