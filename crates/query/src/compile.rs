//! Parse and check queries, with diagnostics shared by requests and definitions.
use crate::check::{Checked, check};
use crate::repair::Known;
use crate::syntax::{Problem, parse, understand};
use crate::words::Words;
use aperture_model::{Error, Result};
pub(crate) const PAGE: &str = include_str!("language.md");
/// Read a query, or explain what is wrong with it.
pub fn read(src: &str, w: &Words, now: i64) -> Result<Checked> {
    understood(src, w, now).map_err(|(t, v)| refused(&t, &v, w, now, &|_| vec![]))
}
/// The query, or its mistakes with the text that they are in.
pub(crate) fn understood(
    src: &str,
    w: &Words,
    now: i64,
) -> std::result::Result<Checked, (String, Vec<Problem>)> {
    match parse(src, w) {
        Ok(q) => check(&q, src, w, now).map_err(|v| (src.to_string(), v)),
        // What we would write instead must hold as well; if it does not, that
        // matters more than how it was written.
        Err(v) => Err(understand(src, w)
            .ok()
            .map(|q| q.0.to_string())
            .and_then(|t| {
                let q = parse(&t, w).ok()?;
                Some((check(&q, &t, w, now).err()?, t))
            })
            .map_or_else(|| (src.to_string(), v), |(v, t)| (t, v))),
    }
}
pub(crate) fn refused(t: &str, v: &[Problem], w: &Words, now: i64, known: Known) -> Error {
    let m = mended(v, t, w, now, known);
    let (say, whole) = m
        .split_once(&format!("\n\n{MENDED}"))
        .map_or((&*m, String::new()), |x| {
            (x.0, format!("\n\n{MENDED}{}", x.1))
        });
    // A name that the project lacks is no question of how to write it.
    let about = match v.iter().find(|p| !p.say.contains("the project has no")) {
        Some(p) => format!("\n\n{}", crate::topics::about(p, t, PAGE, w)),
        None => String::new(),
    };
    Error::invalid(format!("this query cannot be run\n\n{say}{about}{whole}"))
}
/// The mistakes, and the query without them if that can be told.
fn mended(v: &[Problem], src: &str, w: &Words, now: i64, known: Known) -> String {
    let show = |v: &[Problem]| {
        v.iter()
            .map(|p| p.show(src))
            .collect::<Vec<_>>()
            .join("\n\n")
    };
    let whole = |p: &Problem| {
        p.instead
            .as_ref()
            .is_some_and(|i| i.starts_with("find ") || i.starts_with("define "))
    };
    let fixed = v
        .first()
        .and_then(|p| crate::repair::mend(src, p, w, now, known));
    match fixed {
        // All mistakes are gone from it, so that it stands once, at the end.
        Some(t) => format!(
            "{}\n\n{MENDED}\n{t}",
            show(
                &v.iter()
                    .map(|p| Problem {
                        instead: p.instead.clone().filter(|_| !whole(p)),
                        say: p.say.split("; there are ").next().unwrap_or(&p.say).into(),
                        at: p.at
                    })
                    .collect::<Vec<_>>()
            )
        ),
        // What there is instead is said below, for such a thing.
        None => show(
            &v.iter()
                .map(|p| Problem {
                    say: p.say.split("; there are ").next().unwrap_or(&p.say).into(),
                    ..p.clone()
                })
                .collect::<Vec<_>>(),
        ),
    }
}
/// Stands before a query that was corrected.
pub(crate) const MENDED: &str = "If this is what you mean, run it:";
pub(crate) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}
