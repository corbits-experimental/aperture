//! Compile and validate declarations before installing a supplier.
use super::{Arc, Derived, Mutex, Supplier, incremental, schema, words};
use aperture_model::{Error, Limits, PredicateSchema, Result, Scalar};
use aperture_module_api::toml_value::Derive;
/// The current vocabulary ABI uses static strings. Bound the amount of
/// permanent storage a long-running server can allocate for ad hoc names.
fn reserve(word: &str) -> Result<()> {
    static NAMES: Mutex<std::collections::BTreeSet<String>> =
        Mutex::new(std::collections::BTreeSet::new());
    let mut names = NAMES.lock().unwrap();
    if word.len() > 128 || (names.len() >= 16384 && !names.contains(word)) {
        return Err(Error::invalid(
            "derived word exceeds the vocabulary budget (128 bytes per name, 16384 distinct names)",
        ));
    }
    names.insert(word.into());
    Ok(())
}
pub fn extend(
    all: &mut Vec<Arc<dyn Supplier>>,
    definitions: &[Derive],
    limits: &Limits,
) -> Result<()> {
    if definitions.is_empty() {
        return Ok(());
    }
    if definitions.len() > 32 {
        return Err(Error::invalid("at most 32 derived predicates per query"));
    }
    let mut w = words(all);
    w.limits = limits.clone();
    for d in definitions {
        schema::available(&w, &d.word)?;
        let fail = |why: &str| Error::invalid(format!("derive {}: {why}", d.word));
        let checked = crate::compile::read(&d.query, &w, crate::compile::now()).map_err(|e| {
            fail(&format!(
                "definitions can only use earlier predicates (no cycles): {e}"
            ))
        })?;
        if checked.at.is_some()
            || checked.gone.is_some()
            || checked.new.is_some()
            || checked.limit.is_some()
            || !checked.sort.is_empty()
            || !checked.group.is_empty()
            || checked.having.is_some()
            || checked.way.is_some()
            || crate::syntax::parse(&d.query, &w).is_ok_and(|q| !q.show.is_empty())
        {
            return Err(fail(
                "use an unbounded find/where query without display or revision clauses",
            ));
        }
        let kinds = checked
            .items
            .iter()
            .map(|(_, k)| match k.as_slice() {
                [t @ ("file" | "function" | "type")] => Ok(*t),
                _ => Err(fail(
                    "each variable needs a single file, function or type domain",
                )),
            })
            .collect::<Result<Vec<_>>>()?;
        let (keys, value) = match (kinds.as_slice(), d.count) {
            ([_], false) => (kinds.as_slice(), Some(Scalar::Boolean)),
            ([_, _], true) => (&kinds[..1], Some(Scalar::Integer)),
            ([_, _], false) => (kinds.as_slice(), None),
            _ => {
                return Err(fail(
                    "find one entity for a property, or two for a verb or distinct count",
                ));
            }
        };
        let schema = PredicateSchema::new(&format!("derived.{}", d.word), &d.word, keys, value);
        reserve(&d.word)?;
        let reusable = incremental::supported(&checked.plan, all);
        let product = reusable
            && checked.plan.keep.is_none()
            && checked.named.is_empty()
            && schema.value.is_none();
        let next = Derived {
            schema,
            source: d.query.clone(),
            inputs: all.clone(),
            count: d.count,
            product,
            reusable,
            current_only: crate::dependencies::current_only(&checked, all),
        };
        w.add(next.words());
        all.push(Arc::new(next));
    }
    Ok(())
}

/// Reuse the lexer so a semicolon inside a comment, string or code fence
/// never terminates a definition.
pub fn inline(src: &str) -> Result<(Vec<Derive>, &str)> {
    use crate::syntax::{T, lex};
    if !src.contains("derive") {
        return Ok((vec![], src));
    }
    let (tokens, bad, _) = lex(src);
    if !matches!(tokens.first(),Some((T::Word(word),_)) if word=="derive") {
        return Ok((vec![], src));
    }
    if let Some(p) = bad.first() {
        return Err(Error::invalid(format!("{} at byte {}", p.say, p.at.from)));
    }
    let mut rest = tokens.as_slice();
    let mut definitions = vec![];
    while matches!(rest.first(),Some((T::Word(word),_)) if word=="derive") {
        let [_, (T::Word(word), _), (T::Sign("="), _), tail @ ..] = rest else {
            return Err(Error::invalid("derive word = find ...;"));
        };
        let (count, tail) = match tail {
            [(T::Word(w), _), more @ ..] if w == "count" => (true, more),
            _ => (false, tail),
        };
        let end = tail
            .iter()
            .position(|(t, _)| matches!(t, T::Sign(";")))
            .ok_or_else(|| Error::invalid("end a derived predicate with `;`"))?;
        if definitions.len() == 32 || end == 0 {
            return Err(Error::invalid(
                "expected one to 32 nonempty derived predicates",
            ));
        }
        let query = src[tail[0].1.from..tail[end].1.from].trim().to_owned();
        definitions.push(Derive {
            word: word.clone(),
            query,
            count,
        });
        rest = &tail[end + 1..];
    }
    Ok((definitions, &src[rest[0].1.from..]))
}

#[cfg(test)]
mod tests {
    #[test]
    fn inline_parser_preserves_lexer_diagnostics() {
        assert!(super::inline("derive x = find files f; # find files f").is_err());
        let (d, q) =
            super::inline("-- first\nderive x = find files f where f.path = \"a;b\"; find files f")
                .unwrap();
        assert_eq!(d.len(), 1);
        assert_eq!(q, "find files f");
    }
}
