//! Binary project relations projected from complete analysis tables.
use super::*;
use aperture_module_api::toml_value::{Config, ProjectRelation};
use serde_json::Value;

fn types(kind: &str) -> Option<&'static [Type]> {
    match kind {
        "file" => Some(&["file"]),
        "function" => Some(&["function"]),
        _ => None,
    }
}

fn fail(r: &ProjectRelation, why: impl std::fmt::Display) -> Error {
    Error::invalid(format!("[[relation]] {} ({}): {why}", r.word, r.analysis))
}

pub fn check(config: &Config, words: &Words) -> Result<()> {
    for (i, r) in config.relations.iter().enumerate() {
        if !r.predicate.is_empty() {
            continue;
        }
        let w = r.word.as_str();
        if !schema::valid_word(w) {
            return Err(fail(
                r,
                "use lowercase letters, digits and `_`, starting with a letter",
            ));
        }
        if words.is_word(w)
            || crate::syntax::GRAMMAR.contains(&w)
            || config.facts.iter().any(|f| f.word == w)
            || config.relations[..i].iter().any(|other| other.word == w)
        {
            return Err(fail(r, "the query language has this word already"));
        }
        if types(&r.from).is_none() || types(&r.to).is_none() {
            return Err(fail(r, "`from` and `to` must each be file or function"));
        }
        if r.analysis.trim().is_empty()
            || r.source.trim().is_empty()
            || r.target.trim().is_empty()
            || r.source == r.target
        {
            return Err(fail(
                r,
                "give an analysis and two distinct column names in `source` and `target`",
            ));
        }
    }
    Ok(())
}

fn endpoint(s: &Setting, kind: &str, v: &Value) -> Option<u32> {
    let key = v.as_str()?;
    match kind {
        "file" => s.around.file(key),
        "function" => {
            let i = s.graph.idx(NodeId::from_hex(key)?)? as u32;
            callable(&s.node(i)?).then_some(i)
        }
        _ => None,
    }
}

pub(super) fn pairs(s: &Setting, r: &ProjectRelation) -> Result<Facts> {
    let report = declared::report(s, &r.analysis, &r.params, &|why| fail(r, why))?;
    let Shape::Table { columns, rows } = &report.shape else {
        return Err(fail(r, "expected a table"));
    };
    // Absence is meaningful under negation. Never turn a partial table into facts.
    if report.omitted != 0 {
        return Err(fail(
            r,
            format!("incomplete table: {} rows omitted", report.omitted),
        ));
    }
    if r.analysis == "ask" || columns.iter().any(|c| c == "certain") {
        return Err(fail(
            r,
            "use a derived predicate to preserve query certainty",
        ));
    }
    let column = |name: &str| {
        let mut matches = columns.iter().enumerate().filter(|(_, c)| *c == name);
        match (matches.next(), matches.next()) {
            (Some((i, _)), None) => Ok(i),
            _ => Err(fail(r, format!("expected exactly one column `{name}`"))),
        }
    };
    let (a, b) = (column(&r.source)?, column(&r.target)?);
    let mut facts = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter().enumerate() {
        if row.len() != columns.len() {
            return Err(fail(r, format!("wrong number of columns in row {}", i + 1)));
        }
        let read = |col: usize, kind: &str| {
            endpoint(s, kind, &row[col]).map(Val::Id).ok_or_else(|| {
                fail(
                    r,
                    format!(
                        "row {}, `{}`: expected a project {} ({})",
                        i + 1,
                        columns[col],
                        kind,
                        if kind == "file" { "path" } else { "symbol id" }
                    ),
                )
            })
        };
        facts.push((vec![read(a, &r.from)?, read(b, &r.to)?], true));
    }
    facts.sort_unstable();
    facts.dedup();
    Ok(facts)
}
