//! Shared vocabulary naming and typed projections, independent of producer registration.
use crate::{
    plan::Source,
    words::{Prop, Sort, Type, Verb, Words},
};
use aperture_model::{Error, PredicateSchema, Result, Scalar};
use rustc_hash::FxHashSet;
use std::{collections::BTreeMap, sync::Mutex};
/// Words live as long as the program. The same one is kept only once, however
/// often a project is opened.
pub(super) fn kept(s: String) -> &'static str {
    static ALL: Mutex<Option<FxHashSet<&'static str>>> = Mutex::new(None);
    let mut all = ALL.lock().unwrap();
    let all = all.get_or_insert_default();
    if let Some(s) = all.get(s.as_str()) {
        return s;
    }
    let s: &'static str = Box::leak(s.into_boxed_str());
    all.insert(s);
    s
}
pub(super) fn valid_word(w: &str) -> bool {
    w.starts_with(|c: char| c.is_ascii_lowercase())
        && w.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}
pub(super) fn entity(kind: &str) -> &'static [Type] {
    match kind {
        "file" => &["file"],
        "function" => &["function"],
        "type" => &["type"],
        "symbol" => &["symbol"],
        k => {
            static TYPES: Mutex<BTreeMap<String, &'static [Type]>> = Mutex::new(BTreeMap::new());
            TYPES
                .lock()
                .unwrap()
                .entry(k.into())
                .or_insert_with(|| Box::leak(Box::new([kept(k.into())])))
        }
    }
}
pub(super) fn add_word(w: &mut Words, schema: &PredicateSchema, word: &str, rel: &'static str) {
    let of = entity(&schema.key[0]);
    let word = kept(word.into());
    match schema.value {
        None => w
            .verbs
            .push(Verb::new(word, of, entity(&schema.key[1]), rel)),
        Some(t) => {
            let sort = match t {
                Scalar::Boolean => Sort::YesNo,
                Scalar::Text => Sort::Text,
                _ => Sort::Number,
            };
            w.props.push(Prop {
                word,
                of,
                sort,
                from: Source::new(rel, 1),
                old: None,
            });
        }
    }
}
pub(super) fn available(w: &Words, word: &str) -> Result<()> {
    if !valid_word(word) || crate::syntax::GRAMMAR.contains(&word) || w.is_word(word) {
        return Err(Error::invalid(format!(
            "invalid or conflicting predicate word `{word}`; choose a different word"
        )));
    }
    Ok(())
}
