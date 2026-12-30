//! Compare scalars across snapshots. The ordinary checker resolves both
//! sides; the old side reads a private relation indexed by current entity ID.
//! Consequently comparison, uncertainty, grouping and limits use the same
//! evaluator as comparisons between two current properties.
use super::{Asked, Checked, Shown, Words, World};
use crate::{
    Cond, Op, Plan, Source, Val,
    check::Col,
    fast,
    syntax::{T, lex},
    vocabulary::Listed,
    words::{Sort, spelled},
};
use aperture_model::{Error, Result};
use std::collections::{BTreeMap, HashMap};

const OLD: &str = "ask:previous";

pub(super) struct Comparison {
    pub query: String,
    comparisons: usize,
    projections: usize,
}

/// Lower `f.lines increased since "main"` to `f.lines > f.lines at "main"`.
/// Only tokens outside strings, code fences and comments participate.
pub(super) fn comparison(src: &str, words: &mut Words) -> Result<Option<Comparison>> {
    if !["increased", "decreased", "changed"]
        .iter()
        .any(|s| src.contains(s))
    {
        return Ok(None);
    }
    let (tokens, bad, _) = lex(src);
    let mut revisions: BTreeMap<_, BTreeMap<_, _>> = BTreeMap::new();
    let mut edits = vec![];
    for (i, part) in tokens.windows(6).enumerate() {
        let [
            (T::Word(var), _),
            (T::Sign("."), _),
            (T::Word(field), _),
            (T::Word(direction), start),
            (T::Word(since), _),
            (revision, end),
        ] = part
        else {
            continue;
        };
        if since != "since" {
            continue;
        }
        let op = match direction.as_str() {
            "increased" => Op::Gt,
            "decreased" => Op::Lt,
            // Preserve dedicated history predicates and navigation (x.file changed).
            "changed"
                if words.since(&[field, direction]).is_none_or(|(_, n)| n != 2)
                    && !words.around(field)
                    && words.prop(field).is_some() =>
            {
                Op::Ne
            }
            _ => continue,
        };
        let T::Text(rev) = revision else {
            return Err(Error::invalid("put the revision after `since` in quotes"));
        };
        if matches!(tokens[i + 6].0, T::Sign("+" | "-"))
            || i == 0
            || matches!(tokens[i - 1].0, T::Sign("." | "@"))
        {
            return Err(Error::invalid(
                "compare a direct property with a quoted revision",
            ));
        }
        if !matches!(&tokens[..], [(T::Word(find), _), (T::Word(kind), _), (T::Word(name), _), (T::Word(where_), _), ..]
            if find == "find" && words.kind(kind).is_some() && name == var && where_ == "where")
        {
            return Err(Error::invalid(
                "use `find KIND x where x.property increased since \"REV\"` with a single current kind",
            ));
        }
        let literal = &src[end.from..end.to];
        revisions
            .entry((var, field))
            .or_default()
            .insert(rev, literal);
        edits.push((
            start.from..end.to,
            format!("{} {var}.{field} at {literal}", op.sign()),
        ));
    }
    if edits.is_empty() {
        return Ok(None);
    }
    if let Some(p) = bad.first() {
        return Err(Error::invalid(p.show(src)));
    }
    if tokens
        .iter()
        .any(|(t, _)| matches!(t,T::Word(w) if w=="at"))
    {
        return Err(Error::invalid(
            "use `previous(x.field)` to show a compared value; `at` cannot be combined with property changes",
        ));
    }
    let comparisons = edits.len();
    for part in tokens.windows(6) {
        if let [
            (T::Word(p), a),
            (T::Sign("("), _),
            (T::Word(v), _),
            (T::Sign("."), _),
            (T::Word(f), _),
            (T::Sign(")"), b),
        ] = part
            && p == "previous"
        {
            let Some(revs) = revisions.get(&(v, f)) else {
                return Err(Error::invalid(format!(
                    "`previous({v}.{f})` needs a `since` comparison on `{v}.{f}`"
                )));
            };
            if revs.len() != 1 {
                return Err(Error::invalid(format!(
                    "`previous({v}.{f})` is ambiguous: `{v}.{f}` is compared with multiple revisions"
                )));
            }
            let literal = revs.values().next().unwrap();
            edits.push((a.from..b.to, format!("{v}.{f} at {literal}")));
        }
    }
    // Keep the old field and revision as separate lookup keys, including
    // when two conditions on the same field use different baselines.
    for p in &mut words.props {
        if revisions.keys().any(|(_, field)| spelled(p.word, field)) {
            let mut old = Source::new(OLD, 1);
            old.with.push((2, Val::text(crate::words::proper(p.word))));
            p.old = Some((old, 3));
        }
    }
    let projections = edits.len() - comparisons;
    edits.sort_unstable_by_key(|(range, _)| range.start);
    let mut query = String::new();
    let mut pos = 0;
    for (range, replacement) in edits {
        if range.start < pos {
            return Err(Error::invalid("overlapping property changes"));
        }
        query.push_str(&src[pos..range.start]);
        query.push_str(&replacement);
        pos = range.end;
    }
    query.push_str(&src[pos..]);
    Ok(Some(Comparison {
        query,
        comparisons,
        projections,
    }))
}

type Fields = BTreeMap<String, Vec<Source>>;

fn previous(from: &[Source]) -> Option<(&str, &str)> {
    let [s] = from else { return None };
    let [(2, Val::Text(field)), (3, Val::Text(rev))] = &s.with[..] else {
        return None;
    };
    (s.rel == OLD).then_some((field, rev))
}

/// Only accept direct comparisons in the outer condition. Validate every
/// source before opening any snapshot, even for a short-circuited branch.
fn collect(
    c: &Cond,
    name: &str,
    words: &Words,
    by_rev: &mut BTreeMap<String, Fields>,
) -> Result<usize> {
    match c {
        Cond::And(cs) | Cond::Or(cs) => cs
            .iter()
            .try_fold(0, |n, c| Ok(n + collect(c, name, words, by_rev)?)),
        Cond::Compare((a, from), op, (b, old), 0) if a == name && b == name => {
            let Some((field, rev)) = previous(old) else {
                return Ok(0);
            };
            for source in from {
                let p = words
                    .props
                    .iter()
                    .find(|p| spelled(p.word, field) && p.from == *source)
                    .ok_or_else(|| Error::invalid("compare a direct scalar property"))?;
                if matches!(words.property_sort(p), Sort::Json | Sort::Endpoint(_)) {
                    return Err(Error::invalid(format!(
                        "property change requires a scalar field: `{field}`"
                    )));
                }
                if *op != Op::Ne && p.sort != Sort::Number {
                    return Err(Error::invalid(format!(
                        "`increased` and `decreased` require a numeric property: `{field}`"
                    )));
                }
            }
            by_rev
                .entry(rev.into())
                .or_default()
                .insert(field.into(), from.clone());
            Ok(1)
        }
        _ => Ok(0),
    }
}

impl Comparison {
    pub fn snapshot(&self, a: &mut Asked) -> Result<Snapshot> {
        let q = &mut a.q;
        if q.at.is_some() || q.gone.is_some() || q.new.is_some() || q.items.len() != 1 {
            return Err(Error::invalid(
                "a property change compares one current kind; omit `at`, `new since` and `gone since`",
            ));
        }
        let mut by_rev = BTreeMap::new();
        let count = match &q.plan.keep {
            Some(c) => collect(c, &q.plan.find[0].0, &a.words, &mut by_rev)?,
            None => 0,
        };
        if count != self.comparisons {
            return Err(Error::invalid(
                "use direct property comparisons in `where` joined by `and` or `or`",
            ));
        }
        // Retain the checked columns (including their sorts) in projection
        // order so Table::structured stays aligned with the values.
        let mut shown = 0;
        for (title, col) in &mut q.show {
            if let Col::Prop { from, .. } = col
                && let Some((field, _)) = previous(from)
            {
                *title = format!("previous({}.{field})", q.items[0].0);
                shown += 1;
            }
        }
        if shown != self.projections {
            return Err(Error::invalid("`previous` belongs in `show`"));
        }
        let mut out = Snapshot::default();
        if by_rev.len() == 1 {
            out.rev = by_rev.keys().next().cloned();
        }
        for (rev, fields) in by_rev {
            out.current.extend(fields.clone());
            let (values, notes) = a.run(Some(&rev), a.renames(&rev)?, true, move |q, w| {
                let mut values = HashMap::new();
                entities(q, w, |key, id, sure| {
                    let mut row = vec![];
                    for (field, from) in &fields {
                        if let Some((v, certain)) = scalar(w, from, id)? {
                            row.push((Val::text(field), v, sure && certain));
                        }
                    }
                    values.insert(key, row);
                    Ok(())
                })?;
                Ok((values, w.notes()))
            })?;
            out.notes
                .extend(notes.into_iter().map(|n| format!("{rev}: {n}")));
            out.values.push((Val::text(&rev), values));
        }
        Ok(out)
    }
}

type Values = HashMap<String, Vec<(Val, Val, bool)>>;
#[derive(Default)]
pub(super) struct Snapshot {
    pub rev: Option<String>,
    pub notes: Vec<String>,
    current: Fields,
    values: Vec<(Val, Values)>,
}

impl Snapshot {
    pub fn attach(&self, q: &Checked, w: &mut Shown) -> Result<()> {
        let mut facts = vec![];
        entities(q, w, |key, id, _| {
            for from in self.current.values() {
                scalar(w, from, id)?;
            }
            for (rev, values) in &self.values {
                if let Some(row) = values.get(&key) {
                    for (field, value, sure) in row {
                        facts.push((
                            vec![Val::Id(id), value.clone(), field.clone(), rev.clone()],
                            *sure,
                        ));
                    }
                }
            }
            Ok(())
        })?;
        let facts = std::cell::RefCell::new(facts);
        w.db.add(
            Listed::new(OLD, &["entity", "value", "field", "revision"], move || {
                Ok(facts.take())
            })
            .open(1),
        );
        Ok(())
    }
}

fn scalar(w: &dyn World, from: &[Source], id: u32) -> Result<Option<(Val, bool)>> {
    let mut values = fast::values(w.db(), from, id)?;
    match values.as_slice() {
        [(Val::Id(_), _)] => Err(Error::invalid("compare scalar properties, not entities")),
        [] | [_] => Ok(values.pop()),
        _ => Err(Error::invalid(
            "property change needs one scalar value per entity",
        )),
    }
}
/// Enumerate the kind independently of current filters. IDs never cross
/// snapshots; a missing identity or absent value cannot establish a change.
fn entities(
    q: &Checked,
    w: &dyn World,
    mut take: impl FnMut(String, u32, bool) -> Result<()>,
) -> Result<()> {
    let plan = Plan::find(q.plan.find[0].1.clone());
    let mut seen = std::collections::HashSet::new();
    for (i, (row, sure)) in fast::complete(&plan, w.db())?.rows.into_iter().enumerate() {
        if i % 1024 == 0 {
            w.db().progress.check()?;
        }
        let id = row[0];
        let key = w.thing(id).key;
        if key.is_empty() || !seen.insert(key.clone()) {
            return Err(Error::invalid(
                "property change needs a unique identity in each version",
            ));
        }
        take(key, id, sure)?;
    }
    if w.db().incomplete() {
        return Err(Error::invalid("cannot compare incomplete property values"));
    }
    Ok(())
}
