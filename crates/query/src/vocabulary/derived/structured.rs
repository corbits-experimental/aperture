//! Compile a yield declaration without executing its inputs.
use super::reserve;
use super::{Arc, Error, Result, Supplier, Words, schema, yielding::Yielding};
use crate::{
    check::Col,
    syntax::{T, lex},
    vocabulary::records::{Column, Layout},
};
use aperture_module_api::toml_value::Derive;
pub(super) fn parse(d: &Derive, w: &Words, all: &[Arc<dyn Supplier>]) -> Result<Option<Yielding>> {
    let (tokens, bad, old) = lex(&d.query);
    let Some(i) = tokens
        .windows(2)
        .position(|p| matches!(&p[0].0,T::Word(s) if s=="yield") && matches!(p[1].0, T::Sign("{")))
    else {
        return Ok(None);
    };
    let fail = || {
        Error::invalid(
            "expected `find ... yield { source: x, target: y, field: r.value }` with at least one entity key",
        )
    };
    if !bad.is_empty() || !old.is_empty() || d.count {
        return Err(fail());
    }
    let mut rest = &tokens[i + 2..];
    let mut names = vec![];
    let mut exprs = vec![];
    loop {
        let [
            (T::Word(label), _),
            (T::Sign(":"), _),
            (T::Word(var), _),
            tail @ ..,
        ] = rest
        else {
            return Err(fail());
        };
        if !schema::valid_word(label) || names.len() >= 64 {
            return Err(fail());
        }
        reserve(label)?;
        names.push(label.clone());
        let mut expr = var.clone();
        rest = tail;
        while let [(T::Sign("."), _), (T::Word(field), _), tail @ ..] = rest {
            expr.push('.');
            expr.push_str(field);
            rest = tail;
        }
        exprs.push(expr);
        match rest {
            [(T::Sign(","), _), tail @ ..] => rest = tail,
            [(T::Sign("}"), _), (T::End, _)] => break,
            _ => return Err(fail()),
        }
    }
    let body = &d.query[..tokens[i].1.from];
    if !crate::syntax::parse(body, w).is_ok_and(|q| q.show.is_empty()) {
        return Err(fail());
    }
    let source = format!("{body}\nshow {}", exprs.join(", "));
    let q = crate::compile::read(&source, w, crate::compile::now())?;
    if q.at.is_some()
        || q.gone.is_some()
        || q.new.is_some()
        || q.limit.is_some()
        || !q.sort.is_empty()
        || !q.group.is_empty()
        || q.having.is_some()
        || q.way.is_some()
    {
        return Err(fail());
    }
    reserve(&d.word)?;
    let mut layout = Layout::new(&d.word);
    let mut ends = 0;
    for (name, (_, col)) in names.iter().zip(&q.show[q.show.len() - names.len()..]) {
        let ty = match col {
            Col::Thing(i) => match q.items[*i].1.as_slice() {
                [ty] => *ty,
                _ => return Err(fail()),
            },
            Col::Near { via, .. } => {
                w.endpoints
                    .iter()
                    .find(|e| e.rel == via.last().unwrap().rel)
                    .ok_or_else(fail)?
                    .target
            }
            Col::Prop { sort, .. } => {
                layout.add(name, Column::Field(*sort))?;
                continue;
            }
            _ => return Err(fail()),
        };
        layout.add(name, Column::End(ends, ty))?;
        ends += 1;
    }
    if ends == 0 {
        return Err(fail());
    }
    layout.binary();
    Ok(Some(Yielding {
        source,
        names,
        layout,
        inputs: all.to_vec(),
        current: crate::dependencies::current_only(&q, all),
    }))
}
