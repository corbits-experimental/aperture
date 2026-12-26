//! Queries that work, to be shown when it cannot be told what a refused one was
//! meant to be. In trials small models sent the very same query again after a
//! message without one.

/// What each query finds, in the words of someone who looks for it.
static ALL: &str = include_str!("examples.txt");
pub fn all() -> impl Iterator<Item = (&'static str, &'static str)> { ALL.trim_end().split("\n\n").filter_map(|x| x.split_once('\n')) }
/// The beginnings of the words, without what stands in quotes or backticks.
fn words(s: &str) -> Vec<String> {
    let mut open = None;
    let bare: String = s.chars().map(|c| match open { Some(o) => { if c == o { open = None; } ' ' } None if matches!(c, '"' | '`') => { open = Some(c); ' ' } None => c.to_ascii_lowercase() }).collect();
    let mut v: Vec<String> = bare.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '+').filter(|w| w.len() > 2).map(|w| w.trim_end_matches('s').chars().take(6).collect()).collect();
    v.sort(); v.dedup();
    v
}
/// Those that have most in common with this; a word that few of them have
/// counts for more.
pub fn near(src: &str, n: usize) -> Vec<(&'static str, &'static str)> {
    let all: Vec<_> = all().map(|x| (x, words(&format!("{} {}", x.0, x.1)))).collect();
    let asked = words(src);
    let worth: Vec<(f64, &String)> = asked.iter().filter_map(|w| { let have = all.iter().filter(|x| x.1.contains(w)).count(); (have > 0).then(|| ((1.0 + all.len() as f64 / have as f64).ln(), w)) }).collect();
    let mut v: Vec<(f64, (&str, &str))> = all.iter().map(|(x, has)| (worth.iter().filter(|w| has.contains(w.1)).map(|w| w.0).sum::<f64>() / (4.0 + has.len() as f64).sqrt(), *x)).filter(|x| x.0 > 0.0).collect();
    v.sort_by(|a, b| b.0.total_cmp(&a.0));
    v.into_iter().take(n).map(|x| x.1).collect()
}
