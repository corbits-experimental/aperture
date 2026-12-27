//! Properties that a project makes of any analysis or plugin, with `[[fact]]`.

use super::*;
use crate::plan::Source;
use crate::words::*;
use aperture_module_api::toml_value::Fact;
use rustc_hash::FxHashSet;
use serde_json::{Value, json};

pub struct Declared(pub Vec<Fact>);

/// Words live as long as the program. The same one is kept only once, however
/// often a project is opened.
fn kept(s: String) -> &'static str {
    static ALL: Mutex<Option<FxHashSet<&'static str>>> = Mutex::new(None);
    let mut all = ALL.lock().unwrap();
    let all = all.get_or_insert_default();
    if let Some(s) = all.get(s.as_str()) { return s; }
    let s: &'static str = Box::leak(s.into_boxed_str());
    all.insert(s);
    s
}
fn relation(f: &Fact) -> &'static str { kept(format!("{} of {}", f.word, f.of)) }
fn of(f: &Fact) -> Option<&'static [Type]> { match f.of.as_str() { "file" => Some(&["file"]), "function" => Some(&["function"]), _ => None } }
fn sort(f: &Fact) -> Option<Sort> { match f.sort.as_str() { "number" => Some(Sort::Number), "text" => Some(Sort::Choice), _ => None } }
fn fail(f: &Fact, e: impl std::fmt::Display) -> Error { Error::invalid(format!("[[fact]] {}: {e}", f.word)) }

/// Whether these can stand beside the words that are there.
pub fn check(facts: &[Fact], there: &Words) -> Result<()> {
    for (i, f) in facts.iter().enumerate() {
        let w = f.word.as_str();
        if !w.starts_with(|c: char| c.is_ascii_lowercase()) || !w.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') { return Err(fail(f, "a word has only small letters, digits and `_`, and starts with a letter")); }
        let Some(of) = of(f) else { return Err(fail(f, "`of` is file or function")) };
        if sort(f).is_none() { return Err(fail(f, "`type` is number or text")); }
        if let Some(v) = &f.otherwise && value(f, v).is_none() { return Err(fail(f, format!("`otherwise` is not a {}", f.sort))); }
        let taken = there.kind(w).is_some() || there.verbs.iter().any(|v| spelled(v.word, w)) || there.props.iter().any(|p| spelled(p.word, w) && p.of.iter().any(|t| of.contains(t)));
        if taken || crate::syntax::GRAMMAR.contains(&w) || facts[..i].iter().any(|o| o.word == f.word && o.of == f.of) { return Err(fail(f, "the query language has this word already; choose another")); }
    }
    Ok(())
}
/// Numbers in the language are whole.
fn value(f: &Fact, v: &Value) -> Option<Val> { if f.sort == "number" { v.as_f64().map(|n| Val::Int(n.round() as i64)) } else { v.as_str().map(Val::text) } }

fn facts(s: &Setting, f: &Fact) -> Result<Facts> {
    if s.old { return Err(fail(f, "it is known only for the project as it is now")); }
    let a = s.cx.analyses.iter().map(|a| a.manifest()).find(|m| m.id == f.analysis).ok_or_else(|| fail(f, format!("there is no analysis `{}`; if a plugin provides it, is this project trusted?", f.analysis)))?;
    let mut p = f.params.clone();
    if a.params.iter().any(|x| x.name == "limit") { p.entry("limit").or_insert(json!(10_000_000)); }
    // Several words, and several rules of one check, may ask for the same.
    let r = s.cx.memo.get(&format!("fact {} {}", a.id, Value::Object(p.clone())), || (s.cx.run)(&a.id, Value::Object(p)))?;
    let Shape::Ranking { items, .. } = &r.shape else { return Err(fail(f, format!("`{}` does not return a ranking", a.id))) };
    let about = |n: &Node| if f.of == "file" { n.kind == NodeKind::File } else { callable(n) };
    let (mut by, mut rounded): (FxHashMap<u32, Val>, bool) = Default::default();
    for x in items {
        let i = match x.at.id { Some(id) => s.graph.idx(id).map(|i| i as u32), None if f.of == "file" => s.around.file(&x.at.path), None => None };
        let Some(i) = i.filter(|i| s.node(*i).is_some_and(|n| about(&n))) else { continue };
        let v = if f.field.is_empty() { json!(x.value) } else { x.extra.get(&f.field).cloned().ok_or_else(|| fail(f, format!("`{}` gives no `{}` for {}", a.id, f.field, x.label)))? };
        rounded |= v.as_f64().is_some_and(|n| n.fract() != 0.0);
        let v = value(f, &v).ok_or_else(|| fail(f, format!("`{}` gives {v} for {}, which is not a {}", a.id, x.label, f.sort)))?;
        if let Some(o) = by.insert(i, v.clone()) && o != v { return Err(fail(f, format!("`{}` gives two values for {}", a.id, x.label))); }
    }
    if by.is_empty() && !items.is_empty() { return Err(fail(f, format!("`{}` ranks no {}s: each item needs the `id` of one{}", a.id, f.of, if f.of == "file" { ", or its path and no `id`" } else { "" }))); }
    if rounded { s.note(format!("`{}` is rounded to whole numbers.", f.word)); }
    let otherwise = f.otherwise.as_ref().and_then(|v| value(f, v)).unwrap_or(Val::Unknown);
    Ok(s.graph.nodes().filter(|(_, n)| about(n)).map(|(i, _)| (vec![id(i), by.remove(&(i as u32)).unwrap_or_else(|| otherwise.clone())], true)).collect())
}

impl Supplier for Declared {
    fn words(&self) -> Words {
        Words { props: self.0.iter().filter_map(|f| Some(Prop { word: kept(f.word.clone()), of: of(f)?, sort: sort(f)?, from: Source::new(relation(f), 1), old: None })).collect(), ..Default::default() }
    }
    fn relations<'a>(&self, s: &'a Setting<'a>, db: &mut Database<'a>) {
        for f in &self.0 { let f = f.clone(); db.add(Listed::new(relation(&f), &["thing", "value"], move || facts(s, &f)).open(1)); }
    }
}
