//! The part of the language that a mistake is about, explained: how it is
//! written and what can stand there. It says nothing of what was meant, which
//! cannot be known. The text is that of the page: a line of it that belongs to
//! topics begins with their names, as `<!--set,code-->`.

use crate::syntax::{At, Problem, T, lex};
use crate::words::{Sort, Type, Words, proper};

/// Each topic, and what it is called.
const TOPICS: &[(&str, &str)] = &[("clauses", "the parts of a query"), ("condition", "conditions"), ("property", "properties"), ("verb", "verbs"), ("in", "`in`"), ("count", "counts"), ("since", "versions and dates"), ("group", "groups"),
    ("set", "sets"), ("name", "names and paths"), ("code", "code"), ("call", "call paths"), ("data", "data paths"), ("execution", "execution paths"), ("pair", "rows of several things"), ("define", "names for sets")];
pub fn names() -> impl Iterator<Item = &'static str> { TOPICS.iter().map(|t| t.1) }
/// The names of a line, and the line.
fn line(l: &str) -> (Vec<&str>, &str) { l.strip_prefix("<!--").and_then(|l| l.split_once("-->")).map_or((vec![], l), |(t, l)| (t.split(',').collect(), l)) }
/// The page without the names of topics.
pub fn plain(page: &str) -> String { page.split('\n').map(|l| line(l).1).collect::<Vec<_>>().join("\n") }

/// What the page says about a topic.
fn text(topic: &str, page: &str) -> String {
    // All clauses stand together, whatever else they belong to.
    if topic == "clauses" { return page.split('\n').skip_while(|l| !l.starts_with("**Clauses**")).skip(2).map(|l| line(l).1).take_while(|l| !l.is_empty()).collect::<Vec<_>>().join("\n"); }
    page.split('\n').map(line).filter(|l| l.0.contains(&topic)).map(|l| if l.1.starts_with([' ', '-']) { l.1.to_string() } else { format!("- {}", l.1.replace("**", "")) }).collect::<Vec<_>>().join("\n")
}
/// What is known of such a thing, by how it is compared.
fn has(of: Type, w: &Words) -> String {
    let list = |s: &[Sort]| { let mut v: Vec<String> = w.props.iter().filter(|p| p.of.contains(&of) && s.contains(&p.sort)).map(|p| format!("`{}`", proper(p.word))).collect(); v.dedup(); v.join(" ") };
    let sorts = [("numbers", list(&[Sort::Number])), ("yes or no", list(&[Sort::YesNo])), ("text", list(&[Sort::Text, Sort::Path, Sort::Choice])), ("dates", list(&[Sort::Date]))];
    format!("- a {of} has {}", sorts.iter().filter(|s| !s.1.is_empty()).map(|(n, l)| format!("{n}: {l}")).collect::<Vec<_>>().join("; "))
}
/// What such a thing can do, and to what.
fn does(of: Option<Type>, w: &Words) -> String {
    let mut v: Vec<(&str, Vec<Type>)> = vec![];
    for x in w.verbs.iter().filter(|x| x.chain.is_none() && of.is_none_or(|of| x.of.contains(&of))) {
        let n = proper(x.word);
        let to = match v.iter_mut().find(|o| o.0 == n) { Some(o) => &mut o.1, None => { v.push((n, vec![])); &mut v.last_mut().unwrap().1 } };
        for t in x.to { if !to.contains(t) { to.push(t); } }
    }
    if v.is_empty() { return of.map_or(String::new(), |of| format!("- a {of} has no verbs of its own; other things may do something to it")); }
    format!("- {}: {}", of.map_or("the verbs are".into(), |of| format!("a {of} can stand before")), v.iter().map(|(n, to)| format!("`{n}` a {}", to.join(" or "))).collect::<Vec<_>>().join("; "))
}

/// Where a mistake is: the topic, and what kind of thing it is about.
fn place(src: &str, at: At, w: &Words) -> (&'static str, Option<Type>) {
    let t = lex(src).0;
    let i = t.iter().position(|t| t.1.to > at.from).unwrap_or(t.len());
    let word = |i: usize| match t.get(i) { Some((T::Word(x), _)) => x.as_str(), Some((T::Sign(x), _)) => x, _ => "" };
    let back = |n: usize| i.checked_sub(n).map_or("", word);
    let verb = |x: &str| w.verbs.iter().any(|v| v.word.split('|').any(|y| y == x));
    // What was said to be called this.
    let of = |n: &str| (1..t.len()).find(|k| word(*k) == n && (w.kind(word(k - 1)).is_some() || matches!(t[k - 1].0, T::Code(_)))).map(|k| w.kind(word(k - 1)).map_or("code", |k| k.gives));
    let inside = |name: &str| { let mut open = 0; (0..i.min(t.len())).rev().any(|k| match word(k) { ")" => { open += 1; false } "(" if open > 0 => { open -= 1; false } "(" => k > 0 && word(k - 1) == name, _ => false }) };
    if let Some((T::Code(_), a)) = t.get(i) && at.from > a.from { return ("code", None); }
    if word(i) == "." || back(1) == "." { let n = if word(i) == "." { back(1) } else { back(2) }; return ("property", of(n)); }
    // `f.name in [`: a list of values, and no place.
    if matches!(back(1), "in" | "not") && back(3) == "." { return ("property", of(back(4))); }
    if verb(back(1)) || back(1) == "+" { return ("verb", None); }
    if verb(word(i)) { return ("verb", of(back(1))); }
    // Back to where this condition or clause begins.
    let from = (0..i).rev().find(|k| matches!(word(*k), "where" | "and" | "or" | "find" | "show" | "sort" | "group")).unwrap_or(0);
    if let Some(k) = (from..(i + 1).min(t.len())).rev().find(|k| word(*k) == "path") { match word(k.saturating_sub(1)) { "call" => return ("call", None), "data" => return ("data", None), "execution" => return ("execution", None), _ => {} } }
    if (i.saturating_sub(2)..i + 3).any(|k| matches!(word(k), "since" | "changed" | "added" | "gone" | "new")) || back(1) == "at" || word(i) == "at" { return ("since", None); }
    if word(i) == "count" || inside("count") { return ("count", None); }
    if matches!(word(i), "group" | "having") || matches!(word(from), "group") { return ("group", None); }
    if matches!(word(i), "in" | "inside") || matches!(back(1), "in" | "inside") { return ("in", None); }
    if matches!(back(1), "find" | "" | ",") && word(from) == "find" { return ("set", None); }
    // Only after `find` does code get a name.
    if i > 0 && matches!(t[i - 1].0, T::Code(_)) && matches!(t.get(i), Some((T::Word(_), _))) && !crate::syntax::GRAMMAR.contains(&word(i)) { return ("code", None); }
    // `f is …`, `f WORD`, `f.lines is`: something is said of it that cannot be.
    if word(from) != "find" {
        let said = if back(2) == "." { of(back(3)) } else if back(1) == "is" { of(back(2)) } else { of(back(1)).or(of(word(i))) };
        if said.is_some() { return ("property", said); }
        // Nothing is said of anything yet: what could be, of what is looked for.
        if matches!(back(1), "where" | "and" | "or" | "not") { return ("condition", (0..i).find(|k| word(*k) == "find").and_then(|k| w.kind(word(k + 1))).map(|k| k.gives)); }
    }
    if (0..i).any(|k| word(k) == "where") && !matches!(word(from), "show" | "sort") { ("condition", None) } else { ("clauses", None) }
}
fn show(topic: &'static str, of: Option<Type>, page: &str, w: &Words) -> String {
    let title = TOPICS.iter().find(|t| t.0 == topic).map_or(topic, |t| t.1);
    let mut s = format!("About {title}:\n{}", text(topic, page));
    match topic {
        "property" | "condition" => if let Some(of) = of { s += &format!("\n{}\n{}", has(of, w), does(Some(of), w)); },
        "verb" => s += &format!("\n{}", does(of, w)),
        "set" => s += &format!("\n- the kinds are {}", { let mut v: Vec<String> = w.kinds.iter().map(|k| format!("`{}`", proper(k.word))).collect(); let mut seen = vec![]; v.retain(|k| { let new = !seen.contains(k); seen.push(k.clone()); new }); v.join(" ") }),
        _ => {}
    }
    s
}
/// The part of the language that this mistake is about.
pub fn about(p: &Problem, src: &str, page: &str, w: &Words) -> String { let (topic, of) = place(src, p.at, w); show(topic, of, page, w) }
/// The topics that these words are about, the nearest first.
pub fn search(words: &str, n: usize, page: &str, w: &Words) -> Vec<String> {
    // Asked for by its name.
    if let Some(t) = TOPICS.iter().find(|t| [t.0, t.1.trim_matches('`')].contains(&words.trim().trim_matches('`'))) { return vec![show(t.0, None, page, w)]; }
    let stems = |s: &str| -> Vec<String> { let mut v: Vec<String> = s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|x| x.len() > 2).map(|x| x.trim_end_matches('s').chars().take(6).collect()).collect(); v.sort(); v.dedup(); v };
    let asked = stems(words);
    let all: Vec<(&str, Vec<String>, Vec<String>)> = TOPICS.iter().map(|t| (t.0, stems(&format!("{} {}", t.0, t.1)), stems(&show(t.0, None, page, w)))).collect();
    let worth = |x: &String| { let have = all.iter().filter(|t| t.2.contains(x) || t.1.contains(x)).count(); if have == 0 { 0.0 } else { (all.len() as f64 / have as f64).ln() } };
    let mut v: Vec<(f64, &str)> = all.iter().map(|(t, title, text)| (asked.iter().map(|x| worth(x) * if title.contains(x) { 3.0 } else if text.contains(x) { 1.0 } else { 0.0 }).sum(), *t)).filter(|x: &(f64, &str)| x.0 > 0.0).collect();
    v.sort_by(|a, b| b.0.total_cmp(&a.0));
    let best = v.first().map_or(0.0, |x| x.0);
    v.into_iter().take_while(|x| x.0 * 2.0 >= best).take(n).map(|(_, t)| show(TOPICS.iter().find(|x| x.0 == t).unwrap().0, None, page, w)).collect()
}
