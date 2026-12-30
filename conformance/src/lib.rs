//! What Aperture gets right and wrong, one feature of a language at a time,
//! against what compilers, module systems and Git say. See `README.md`.
pub mod cases;
pub mod derive;
pub mod facts;
pub mod flow;
pub mod history;
pub mod oracles;

use cases::Case;
use facts::Facts;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

pub const LANGUAGES: [&str; 6] = ["typescript", "go", "rust", "python", "git", "css"];

/// One thing an oracle says about a case.
#[derive(Clone, Debug, PartialEq)]
pub struct Expected { pub case: String, pub facet: String, pub place: String, pub name: String, pub answers: BTreeSet<String> }

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    Right,
    /// Right, but said to be a guess.
    Guess,
    /// Nothing is said, or not all of it.
    Missing,
    /// Something else is said, as a guess.
    WrongGuess,
    /// Something else is said, as certain.
    Wrong,
}
impl Outcome {
    pub fn as_str(self) -> &'static str { match self { Outcome::Right => "right", Outcome::Guess => "guess", Outcome::Missing => "missing", Outcome::WrongGuess => "wrong-guess", Outcome::Wrong => "wrong" } }
}
#[derive(Clone, Debug)]
pub struct Checked { pub expected: Expected, pub outcome: Outcome, pub said: BTreeSet<String> }
impl Checked {
    /// What stands in `known/<language>.tsv`, without what was said instead.
    pub fn key(&self) -> String { let e = &self.expected; format!("{}\t{}\t{}\t{}\t{}", e.case, e.facet, e.place, e.name, self.outcome.as_str()) }
}

/// A number for the text of the cases, so that answers for others are noticed.
pub fn stamp(cases: &[Case]) -> String {
    let h = cases.iter().flat_map(|c| std::iter::once(&c.name).chain(&c.tags).chain(c.files.iter().flat_map(|f| [&f.0, &f.1]))).flat_map(|s| s.bytes().chain([0])).fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    format!("# {h:016x}")
}
fn lines(dir: &str, language: &str) -> Vec<String> { std::fs::read_to_string(cases::home().join(dir).join(format!("{language}.tsv"))).unwrap_or_default().lines().map(String::from).collect() }
pub fn parse(line: &str) -> Option<Expected> {
    let v: Vec<&str> = line.split('\t').collect();
    (v.len() == 5).then(|| Expected { case: v[0].into(), facet: v[1].into(), place: v[2].into(), name: v[3].into(), answers: v[4].split(' ').filter(|a| !a.is_empty()).map(String::from).collect() })
}
pub fn expected(language: &str, cases: &[Case]) -> Vec<Expected> {
    let l = lines("expected", language);
    assert!(l.first() == Some(&stamp(cases)), "the {language} cases have changed since the oracle was asked: cargo run -p aperture-conformance -- ask {language}");
    l.iter().filter_map(|l| parse(l)).collect()
}
pub fn known(language: &str) -> BTreeSet<String> { lines("known", language).into_iter().filter(|l| !l.is_empty()).collect() }

/// `outside` is a definition that is not in the project, and `unknown` one
/// that the oracle cannot know, so nothing may be said to be certain. `local=`
/// begins a variable or parameter and `maybe=` what is a definition only in a
/// way: Aperture may leave those out, but not say something else. `either` says
/// that builds differ, one with an answer here and one with one outside, so
/// that neither is certain.
fn judge(e: &Expected, facts: &Facts) -> (Outcome, BTreeSet<String>) {
    // A way for the value is told, that there is none is not.
    if e.facet == "flow" {
        let s = facts.get(&("flow".to_string(), e.place.clone()));
        let o = match (e.answers.contains("yes"), s) { (true, Some(s)) if s.certain => Outcome::Right, (true, Some(_)) => Outcome::Guess, (true, None) => Outcome::Missing, (false, None) => Outcome::Right, (false, Some(s)) => if s.certain { Outcome::Wrong } else { Outcome::WrongGuess } };
        return (o, [if s.is_some() { "yes" } else { "no" }.to_string()].into());
    }
    let facet = if e.facet == "call" { "use" } else { &e.facet };
    // `nothing` may as well not be said.
    if e.answers.contains("nothing") { return if let Some(s) = facts.get(&(facet.to_string(), e.place.clone())) { (Outcome::Wrong, s.answers.clone()) } else { (Outcome::Right, BTreeSet::new()) }; }
    let maybe = |a: &String| a == "outside" || a == "unknown" || a == "either" || a.starts_with("local") || a.starts_with("maybe");
    let Some(s) = facts.get(&(facet.to_string(), e.place.clone())) else {
        let nothing = e.answers.is_empty() || if facet == "use" { e.answers.iter().any(maybe) } else { e.answers.iter().all(maybe) };
        return (if nothing { Outcome::Right } else { Outcome::Missing }, BTreeSet::new());
    };
    let maybe = |a: &String| maybe(a);
    if e.answers.contains("unknown") { return (if s.certain && !s.answers.is_empty() { Outcome::Wrong } else { Outcome::Right }, s.answers.clone()); }
    let want: BTreeSet<String> = e.answers.iter().filter(|a| !matches!(a.as_str(), "outside" | "either")).map(|a| a.trim_start_matches("local=").trim_start_matches("maybe=").to_string()).collect();
    let bad = s.answers.iter().any(|a| !want.contains(a));
    // A name may have several definitions (overloads, merged types): one will do.
    let one = matches!(facet, "use");
    let all = if one { want.is_empty() || !s.answers.is_disjoint(&want) } else { e.answers.iter().filter(|a| !maybe(a)).all(|a| s.answers.contains(a)) };
    let either = e.answers.contains("either");
    let open = either || !e.answers.is_empty() && e.answers.iter().all(maybe);
    let o = match (bad, all, s.certain) {
        (false, true, true) if either => Outcome::Wrong,
        // Then a guess is all that can be said.
        (false, true, false) if open => Outcome::Right,
        // What may run is never said to be certain.
        (true, _, true) if facet != "runs" => Outcome::Wrong,
        (true, ..) => Outcome::WrongGuess,
        (false, false, _) => Outcome::Missing,
        (false, true, _) if e.facet == "call" && !s.call && !want.is_empty() => Outcome::Missing,
        (false, true, true) => Outcome::Right,
        // Another case may name something of this name that nobody can link.
        (false, true, false) => if s.answers.is_empty() || e.facet == "unused" { Outcome::Right } else { Outcome::Guess },
    };
    (o, s.answers.clone())
}

pub fn check(language: &str) -> (Vec<Case>, Vec<Checked>) {
    let cases = cases::read(language);
    let expected = expected(language, &cases);
    let d = tempfile::tempdir().unwrap();
    let roots = if language == "git" { history::lay_out(&cases, d.path()) } else { cases::lay_out(&cases, d.path(), false) };
    let mut facts = Facts::new();
    for r in roots { facts.extend(if language == "git" { history::of(&r) } else { facts::of(&r) }); }
    let mut out: Vec<Checked> = expected.into_iter().map(|e| { let (outcome, said) = judge(&e, &facts); Checked { expected: e, outcome, said } }).collect();
    // What is said where the oracle says nothing: only where it says all.
    // Who calls is asked where the call itself is understood.
    out.retain(|c| c.expected.facet != "caller" || !c.said.is_empty());
    let told: BTreeSet<(&str, &str)> = out.iter().map(|c| (if c.expected.facet == "call" { "use" } else { c.expected.facet.as_str() }, c.expected.place.as_str())).collect();
    let facets: BTreeSet<&str> = out.iter().map(|c| c.expected.facet.as_str()).collect();
    // What a broken line is said to be nobody can judge.
    let broken: BTreeSet<String> = cases.iter().flat_map(|c| c.broken()).collect();
    let line = |p: &str| p.splitn(3, ':').take(2).collect::<Vec<_>>().join(":");
    let more: Vec<Checked> = facts.iter().filter(|((_, p), _)| !broken.contains(&line(p))).filter(|((f, p), s)| matches!(f.as_str(), "def" | "import" | "runs" | "implements" | "use" | "cycle" | "diff") && facets.contains(f.as_str()) && !told.contains(&(f, p)) && !(matches!(f.as_str(), "import" | "use") && s.answers.is_empty()))
        .filter_map(|((f, p), s)| Some(Checked { expected: Expected { case: cases.iter().find(|c| p.split('/').next() == Some(&c.name))?.name.clone(), facet: f.clone(), place: p.clone(), name: "-".into(), answers: BTreeSet::new() }, outcome: if s.certain && f != "runs" { Outcome::Wrong } else { Outcome::WrongGuess }, said: s.answers.clone() })).collect();
    out.extend(more);
    (cases, out)
}

/// What differs from `known/<language>.tsv`: (now wrong, now right).
pub fn differences(language: &str, checked: &[Checked]) -> (Vec<Checked>, Vec<String>) {
    let known = known(language);
    let gaps: Vec<&Checked> = checked.iter().filter(|c| c.outcome != Outcome::Right).collect();
    let now: BTreeSet<String> = gaps.iter().map(|c| c.key()).collect();
    (gaps.into_iter().filter(|c| !known.contains(&c.key())).cloned().collect(), known.difference(&now).cloned().collect())
}
pub fn show(c: &Checked) -> String {
    let join = |s: &BTreeSet<String>| if s.is_empty() { "nothing".into() } else { s.iter().cloned().collect::<Vec<_>>().join(" ") };
    let e = &c.expected;
    format!("{:<11} {} {} {}: {}, but Aperture says {}", c.outcome.as_str(), e.facet, e.place, e.name, join(&e.answers), join(&c.said))
}

/// The features, the languages that have them, and what they are.
pub fn features() -> Vec<(String, Vec<String>, String)> {
    std::fs::read_to_string(cases::home().join("features.txt")).unwrap().lines().filter(|l| !l.is_empty() && !l.starts_with('#')).map(|l| {
        let v: Vec<&str> = l.split('|').map(str::trim).collect();
        assert!(v.len() == 3, "features.txt: {l}");
        let of = if v[1] == "all" { LANGUAGES[..4].iter().map(|s| s.to_string()).collect() } else { v[1].split_whitespace().map(|s| match s { "ts" => "typescript", "py" => "python", s => s }.to_string()).collect() };
        (v[0].into(), of, v[2].into())
    }).collect()
}

/// Features down, languages across: right of all, and how many are wrong.
pub fn table(all: &BTreeMap<String, (Vec<Case>, Vec<Checked>)>) -> String {
    let mut out = String::from("| Feature | TypeScript | Go | Rust | Python | Git | CSS |\n|---|---|---|---|---|---|---|\n");
    for (feature, of, what) in features() {
        write!(out, "| `{feature}`: {what} |").unwrap();
        for l in LANGUAGES {
            let cell = match all.get(l) {
                _ if !of.iter().any(|x| x == l) => "–".into(),
                None => "?".into(),
                Some((cases, checked)) => {
                    let names: BTreeSet<&str> = cases.iter().filter(|c| c.feature == feature || c.tags.contains(&feature)).map(|c| c.name.as_str()).collect();
                    let these: Vec<&Checked> = checked.iter().filter(|c| names.contains(c.expected.case.as_str())).collect();
                    let n = |f: fn(Outcome) -> bool| these.iter().filter(|c| f(c.outcome)).count();
                    if names.is_empty() { "**no case**".into() } else {
                        let (right, wrong) = (n(|o| o == Outcome::Right), n(|o| o == Outcome::Wrong));
                        let mark = if right == these.len() { "✓" } else if wrong > 0 { "✗" } else { "~" };
                        format!("{mark} {right}/{}{}", these.len(), if wrong > 0 { format!(", {wrong} wrong") } else { String::new() })
                    }
                }
            };
            write!(out, " {cell} |").unwrap();
        }
        out.push('\n');
    }
    out
}
