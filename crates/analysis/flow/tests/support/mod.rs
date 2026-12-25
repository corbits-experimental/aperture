//! Questions about a fragment, one per line:
//!
//! `a() -> b() / c() = sure`: can `b()` run after `a()` without `c()`?
//! `x ~> y / z = maybe`: can the value at `x` reach `y` without `z`?
//!
//! Code is named by its text, `x#2` for the second time it stands there.
//! `entry`, `exit` and `failed` are those of the function around the other
//! end. The answer is `sure`, `maybe` or `no`.
#![allow(dead_code)]
use aperture_analysis_flow::*;
use aperture_model::Span;
use aperture_module_api::LanguageModule;

pub fn read(m: &dyn LanguageModule, path: &str, src: &str) -> FileFlow {
    let t = m.parse(path, src).unwrap();
    assert!(!t.root_node().has_error() || src.contains("BROKEN"), "does not parse: {src}\n{}", t.root_node().to_sexp());
    analyze_file(m, path, src).unwrap()
}
pub fn find(src: &str, what: &str) -> Span {
    let (text, nth) = match what.rsplit_once('#') { Some((t, n)) if n.parse::<usize>().is_ok() => (t, n.parse().unwrap()), _ => (what, 1) };
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let (first, last) = (text.chars().next(), text.chars().last());
    src.match_indices(text)
        .filter(|(i, _)| !(word(first) && word(src[..*i].chars().last()) || word(last) && word(src[i + text.len()..].chars().next())))
        .nth(nth - 1).map(|(i, _)| Span { start: i as u32, end: (i + text.len()) as u32 })
        .unwrap_or_else(|| panic!("no `{what}` in\n{src}"))
}
fn end(f: &FileFlow, src: &str, what: &str, other: &str) -> At {
    let home = || if ["entry", "exit", "failed"].contains(&other) { f.functions.len().min(2) as u32 - 1 } else { f.function_at(find(src, other)) };
    match what { "entry" => At::Entry(home()), "exit" => At::Exit(home()), "failed" => At::Failed(home()), _ => At::Code(find(src, what)) }
}
fn say(certain: Option<bool>) -> &'static str { match certain { Some(true) => "sure", Some(false) => "maybe", None => "no" } }

pub fn ask(m: &dyn LanguageModule, path: &str, src: &str, questions: &str) -> FileFlow {
    let f = read(m, path, src);
    let mut wrong = vec![];
    for q in questions.lines().map(str::trim).filter(|q| !q.is_empty()) {
        let (what, want) = q.rsplit_once(" = ").expect(q);
        let (order, (a, rest)) = match what.split_once(" -> ") { Some(x) => (true, x), None => (false, what.split_once(" ~> ").expect(q)) };
        let (b, avoid) = rest.split_once(" / ").unwrap_or((rest, ""));
        let avoid: Vec<Span> = avoid.split(" / ").filter(|x| !x.is_empty()).map(|x| find(src, x)).collect();
        let got = if order { f.path(end(&f, src, a, b), end(&f, src, b, a), &avoid).map(|r| r.certain) } else {
            for x in [a, b] { assert!(!f.places_at(find(src, x)).is_empty(), "no place for `{x}` in\n{src}"); }
            f.value_path(find(src, a), find(src, b), &avoid).map(|r| r.certain)
        };
        if say(got) != want { wrong.push(format!("{q}, but got {}", say(got))); }
    }
    assert!(wrong.is_empty(), "\n{src}\n\n{}\n", wrong.join("\n"));
    f
}
pub fn gaps(f: &FileFlow) -> Vec<Why> { let mut g: Vec<Why> = f.gaps.iter().map(|g| g.why).collect(); g.sort(); g.dedup(); g }
