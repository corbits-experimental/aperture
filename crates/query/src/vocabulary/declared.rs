//! Properties that a project makes of any analysis or plugin, with `[[fact]]`.

use super::*;
use crate::plan::Source;
use crate::words::*;
use aperture_module_api::toml_value::Fact;
use super::schema::{kept,valid_word};
use serde_json::{Value, json};

pub struct Declared(pub Vec<Fact>);

fn relation(f: &Fact) -> &'static str { kept(format!("{} of {}", f.word, f.of)) }
fn of(f: &Fact) -> Option<&'static [Type]> { match f.of.as_str() { "file" => Some(&["file"]), "function" => Some(&["function"]), _ => None } }
fn sort(f: &Fact) -> Option<Sort> { match f.sort.as_str() { "number" => Some(Sort::Number), "text" => Some(Sort::Choice), _ => None } }
fn fail(f: &Fact, e: impl std::fmt::Display) -> Error { Error::invalid(format!("[[fact]] {}: {e}", f.word)) }


/// Whether these can stand beside the words that are there.
pub fn check(facts: &[Fact], there: &Words) -> Result<()> {
    for (i, f) in facts.iter().enumerate() {
        let w = f.word.as_str();
        if !valid_word(w) { return Err(fail(f, "a word has only small letters, digits and `_`, and starts with a letter")); }
        let Some(of) = of(f) else { return Err(fail(f, "`of` is file or function")) };
        if sort(f).is_none() { return Err(fail(f, "`type` is number or text")); }
        if let Some(v) = &f.otherwise && value(f, v).is_none() { return Err(fail(f, format!("`otherwise` is not a {}", f.sort))); }
        let taken = there.kind(w).is_some() || there.verbs.iter().any(|v| spelled(v.word, w)) || there.props.iter().any(|p| spelled(p.word, w) && p.of.iter().any(|t| of.contains(t)));
        if taken || crate::syntax::GRAMMAR.contains(&w) || facts[..i].iter().any(|o| o.word == f.word && o.of == f.of) { return Err(fail(f, "the query language has this word already; choose another")); }
    }
    Ok(())
}
/// Numbers in the language are whole.
fn value(f: &Fact, v: &Value) -> Option<Val> {
    if f.sort != "number" { return v.as_str().map(Val::text); }
    if let Some(i) = v.as_i64() { return Some(Val::Int(i)); }
    if !v.is_f64() { return None; }
    let n = v.as_f64()?.round();
    (n >= i64::MIN as f64 && n < -(i64::MIN as f64)).then_some(Val::Int(n as i64))
}

pub(super) fn report(s: &Setting, analysis: &str, params: &serde_json::Map<String, Value>, fail: &dyn Fn(String) -> Error) -> Result<Arc<Report>> {
    if s.old { return Err(fail("it is known only for the project as it is now".into())); }
    let a = s.cx.analyses.iter().map(|a| a.manifest()).find(|m| m.id == analysis).ok_or_else(|| fail(format!("there is no analysis `{analysis}`; if a plugin provides it, is this project trusted?")))?;
    let mut p = params.clone();
    if a.params.iter().any(|x| x.name == "limit") { p.entry("limit").or_insert(json!(10_000_000)); }
    s.cx.memo.get(&format!("fact {} {}", a.id, Value::Object(p.clone())), || (s.cx.run)(&a.id, Value::Object(p)))
}

pub(super) fn facts(s: &Setting, f: &Fact) -> Result<Facts> {
    let r = report(s, &f.analysis, &f.params, &|why| fail(f, why))?;
    let Shape::Ranking { items, .. } = &r.shape else { return Err(fail(f, format!("`{}` does not return a ranking", f.analysis))) };
    let about = |n: &Node| if f.of == "file" { n.kind == NodeKind::File } else { callable(n) };
    if r.omitted != 0 { return Err(fail(f, format!("incomplete ranking: {} rows omitted", r.omitted))); }
    let mut by = FxHashMap::<u32, (Value, Val)>::default();
    let fractional = |v: &Value| v.as_f64().is_some_and(|n| n.fract() != 0.0);
    let mut rounded = f.otherwise.as_ref().is_some_and(fractional);
    for (row, x) in items.iter().enumerate() {
        let i = match x.at.id { Some(id) => s.graph.idx(id).map(|i| i as u32), None if f.of == "file" => s.around.file(&x.at.path), None => None };
        let i = i.filter(|i| s.node(*i).is_some_and(|n| about(&n))).ok_or_else(|| fail(f, format!("{} row {}: unresolved {} `{}`", f.analysis, row + 1, f.of, x.label)))?;
        let raw = if f.field.is_empty() { json!(x.value) } else { x.extra.get(&f.field).cloned().ok_or_else(|| fail(f, format!("`{}` gives no `{}` for {}", f.analysis, f.field, x.label)))? };
        rounded |= fractional(&raw);
        let v = value(f, &raw).ok_or_else(|| fail(f, format!("`{}` gives {raw} for {}, expected {} in range", f.analysis, x.label, f.sort)))?;
        if let Some((old, _)) = by.get(&i) && *old != raw { return Err(fail(f, format!("`{}` gives two values for {}: {old} and {raw}", f.analysis, x.label))); }
        by.insert(i, (raw, v));
    }
    if rounded { s.note(format!("`{}` is rounded to whole numbers.", f.word)); }
    let otherwise = f.otherwise.as_ref().and_then(|v| value(f, v)).unwrap_or(Val::Unknown);
    Ok(s.graph.nodes().filter(|(_, n)| about(n)).map(|(i, _)| (vec![id(i), by.remove(&(i as u32)).map(|(_, v)| v).unwrap_or_else(|| otherwise.clone())], true)).collect())
}

impl Supplier for Declared {
    fn words(&self) -> Words {
        Words { props: self.0.iter().filter_map(|f| Some(Prop { word: kept(f.word.clone()), of: of(f)?, sort: sort(f)?, from: Source::new(relation(f), 1), old: None })).collect(), ..Default::default() }
    }
    fn relations<'a>(&self, s: &'a Setting<'a>, db: &mut Database<'a>) {
        for f in &self.0 { let f = f.clone(); db.add(Listed::new(relation(&f), &["thing", "value"], move || facts(s, &f)).open(1)); }
    }
}
