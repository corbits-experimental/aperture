//! Facts about a small project, through the same doors as a real one.

use aperture_lib::model::*;
use aperture_lib::module_api::*;
use aperture_query::vocabulary::{Listed, Setting, Supplier};
use aperture_query::words::*;
use aperture_query::{Ask, Database, Set, Source, Val};
use std::sync::{Arc, Mutex};

type Work = Box<dyn FnOnce(&AnalysisContext) + Send>;
struct Lab(Mutex<Option<Work>>);
impl Analysis for Lab {
    fn manifest(&self) -> Manifest { Manifest::new("lab", "") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> { self.0.lock().unwrap().take().unwrap()(cx); Ok(Report::new("", Shape::Table { columns: vec![], rows: vec![] })) }
}
fn project(files: &[(&str, &str)], work: impl FnOnce(&AnalysisContext) + Send + 'static) {
    let d = tempfile::tempdir().unwrap();
    for (p, s) in files { let p = d.path().join(p); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, s).unwrap(); }
    let mut m = aperture_lib::modules();
    m.analyses.push(Arc::new(Lab(Mutex::new(Some(Box::new(work))))));
    let ap = aperture_lib::Aperture::with(d.path(), Default::default(), m, aperture_lib::memory_stores(d.path())).unwrap();
    ap.refresh().unwrap();
    ap.analyze("lab", &Default::default()).unwrap();
}
const FILES: &[(&str, &str)] = &[
    ("lib/format.ts", "export function price() { return 1 }\nexport function plain() { return 2 }\nexport function other() { return 3 }\nexport function handed() { return 4 }\n"),
    ("lib/format.test.ts", "import { price, plain, other, handed } from './format';\nprice(); plain(); other(); handed();\n"),
    // Build output that is not there, so these names lead nowhere.
    ("app/chart.ts", "import { price } from 'lib/dist/format';\nimport { other as o } from 'lib/dist/format';\nexport function chart() { return price() + o() }\n"),
    ("app/hand.ts", "import { handed } from '../lib/format';\nexport const all = [handed];\n"),
];
/// The answer to a query, with these suppliers added to the usual ones.
fn asked(cx: &AnalysisContext, more: Vec<Arc<dyn Supplier>>, q: &str) -> Result<Vec<String>> {
    let mut ask = Ask::default();
    ask.suppliers.extend(more);
    let params = Params::build(&ask.manifest(), serde_json::json!({ "query": q }).as_object().unwrap()).unwrap();
    let r = ask.run(&AnalysisContext { params, ..*cx })?;
    let Shape::Table { rows, .. } = r.shape else { panic!() };
    Ok(rows.into_iter().map(|r| r.iter().map(|v| v.as_str().map_or(v.to_string(), str::to_string)).collect::<Vec<_>>().join(" ")).collect())
}
#[test]
fn a_use_that_leads_nowhere_leaves_absence_uncertain() {
    project(FILES, |cx| {
        let mut v = asked(cx, vec![], "find functions f where f in \"lib\" and count(anything g where g calls f and g.is_test) > 0 and count(anything h where h calls f and not h.is_test) = 0 show f.name").unwrap();
        v.sort();
        assert_eq!(v, ["handed possibly", "other possibly", "plain yes", "price possibly"]);
    });
}
#[test]
fn code_is_found_with_the_function_around_it() {
    project(FILES, |cx| {
        let like = |p: &str| asked(cx, vec![], &format!("find `{p}` x show x.function, x.file"));
        assert_eq!(like("price() + $X").unwrap(), ["chart app/chart.ts"]);
        assert_eq!(like("plain()").unwrap(), [" lib/format.test.ts"]);
        assert!(like("if (").is_err());
    });
}

/// Results of some other checker, such as a SARIF file could hold: a supplier
/// from outside brings its own kind, relation, verb and properties.
struct Findings;
impl Supplier for Findings {
    fn words(&self) -> Words {
        const F: &[Type] = &["finding"];
        let prop = |word, sort, col| Prop { word, of: F, sort, from: Source::new("findings", col), old: None };
        Words {
            kinds: vec![Kind { word: "findings", gives: "finding", set: Set::from("findings", vec![], 0) }],
            verbs: vec![Verb::new("blames", F, &["function"], "foundin")],
            props: vec![prop("rule", Sort::Text, 1), prop("severity", Sort::Number, 2)],
            within: vec![Within { nests: false, of: F, gives: &["function"], rel: "foundin" }],
            ..Default::default()
        }
    }
    fn relations<'a>(&self, s: &'a Setting<'a>, db: &mut Database<'a>) {
        const ALL: &[(&str, i64, &str, bool)] = &[("null-deref", 3, "price", true), ("style", 1, "price", true), ("null-deref", 3, "chart", false)];
        let make = move |i: usize| Val::Id(s.make("finding", &i.to_string(), ALL[i].0, None));
        db.add(Listed::new("findings", &["finding", "rule", "severity"], move || Ok(ALL.iter().enumerate().map(|(i, f)| (vec![make(i), Val::text(f.0), Val::Int(f.1)], true)).collect())));
        db.add(Listed::new("foundin", &["finding", "function"], move || Ok(ALL.iter().enumerate().map(|(i, f)| (vec![make(i), Val::Id(s.graph.nodes().map(|n| n.1).position(|n| n.name() == f.2).unwrap() as u32)], f.3)).collect())));
    }
}
#[test]
fn another_crate_can_add_words() {
    project(FILES, |cx| {
        let e = asked(cx, vec![], "find findings x").err().unwrap().to_string();
        assert!(e.contains("not available yet"), "{e}");
        let with = |q: &str| { let mut v = asked(cx, vec![Arc::new(Findings)], q).unwrap_or_else(|e| panic!("{e}")); v.sort(); v };
        assert_eq!(with("find findings x where x.severity > 2 show x.rule, count(functions f where f in \"lib\")"), ["null-deref 4", "null-deref 4"]);
        assert_eq!(with("find functions f where (findings x where x.severity >= 3) blames f"), ["chart app/chart.ts:3 possibly", "price lib/format.ts:1 yes"]);
        assert_eq!(with("find findings x where x in (functions f where tests calls f) and x.rule like \"s*\""), ["style"]);
        assert_eq!(with("find findings x, functions f where x blames f and x.severity = 1 show x.rule, f.name"), ["style price"]);
        let e = asked(cx, vec![Arc::new(Findings)], "find finding x").err().unwrap().to_string();
        assert!(e.contains("try: findings"), "{e}");
    });
}
#[test]
fn an_assignment_is_found_where_it_declares_too() {
    project(&[("a.ts", "const a = open(1); let b: T = open(2); c = open(3); d == open(4);\n"), ("b.go", "package b\nfunc f() { x := open(1); var y = open(2); z = open(3) }\n"), ("c.rs", "fn f() { let mut x = open(1); y = open(2); }\n")], |cx| {
        let mut v = asked(cx, vec![], "find $X of `$X = open($$$)` x show x.text").unwrap();
        v.sort();
        assert_eq!(v, ["a", "b", "c", "x", "x", "y", "y", "z"]);
    });
}
/// None of these classes says that it is a `Closer`, but each one fits, so
/// each may be what runs. Only the first that was found used to count.
#[test]
fn every_class_that_fits_may_be_what_runs() {
    project(&[("a.ts", "export interface Closer { close(): void }\nexport class A { close() { return; } }\nexport class B { close() { return; } }\nexport class C { close() { return; } }\nexport function end(c: Closer) { c.close(); }\nexport function main() { end(new A()); end(new B()); end(new C()); }\n")], |cx| {
        let mut v = asked(cx, vec![], "find functions f where nothing calls f show f.qname").unwrap();
        v.sort();
        assert_eq!(v, ["A.close possibly", "B.close possibly", "C.close possibly", "main yes"]);
    });
}
