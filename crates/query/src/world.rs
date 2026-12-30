//! Snapshot interface and verification of quoted references before evaluation.
use crate::{
    check::Checked,
    fast,
    plan::Plan,
    relation::{Database, Val},
    syntax::{Problem, wrong},
};
use aperture_model::{Result, nearest};
/// How a thing is shown. `key` is the same in every version of a project.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Thing {
    pub label: String,
    pub place: String,
    pub key: String,
}
/// One version of a project.
pub trait World {
    fn db(&self) -> &Database<'_>;
    fn thing(&self, id: u32) -> Thing;
    /// What to say along with the answer.
    fn notes(&self) -> Vec<String> {
        vec![]
    }
    /// What a property can be in any project. That this one has none of it is
    /// an answer and no mistake, so that a rule can go from one to another.
    fn known(&self, _property: &str) -> Vec<&'static str> {
        vec![]
    }
}

/// Do all things named in quotes exist?
pub fn named(q: &Checked, w: &dyn World) -> Result<Vec<Problem>> {
    let mut out = vec![];
    for n in &q.named {
        // What cannot be listed cannot be missed.
        if n.of.is_some()
            && n.near.iter().any(|(r, ..)| {
                w.db()
                    .get(r)
                    .is_ok_and(|r| r.cost(&vec![false; r.columns().len()]).is_none())
            })
        {
            continue;
        }
        if !fast::run(&Plan::find(n.set.clone()), w.db())?
            .rows
            .is_empty()
        {
            continue;
        }
        let (name, path) = (&n.text, n.path);
        let mut all: Vec<String> = vec![];
        for (rel, with, col) in &n.near {
            w.db().lookup(
                rel,
                &vec![None; w.db().get(rel)?.columns().len()],
                &[],
                &mut |r, _| {
                    if with.iter().all(|(c, t)| t.ok(&r[*c]))
                        && let Val::Text(t) = &r[*col]
                    {
                        all.push(t.to_string());
                    }
                },
            )?;
        }
        all.sort_unstable();
        all.dedup();
        if let Some(of) = &n.of {
            if w.known(of).contains(&name.as_str()) {
                continue;
            }
            all.retain(|v| !v.is_empty());
            // Part of a name is what people know: `"Ada"` of `"Ada L."`.
            let small = name.to_lowercase();
            let like: Vec<&String> = all
                .iter()
                .filter(|v| v.to_lowercase().contains(&small))
                .collect();
            if let [one] = like[..] {
                out.push(wrong(n.at, format!("no `{of}` is \"{name}\"")).or(format!("\"{one}\"")));
                continue;
            }
            if !like.is_empty() && all.len() > 12 {
                let more = like.len().saturating_sub(5);
                out.push(wrong(
                    n.at,
                    format!(
                        "no `{of}` is \"{name}\"; it is part of {}{}",
                        like.iter()
                            .take(5)
                            .map(|v| format!("\"{v}\""))
                            .collect::<Vec<_>>()
                            .join(", "),
                        if more > 0 {
                            format!(" and {more} more")
                        } else {
                            String::new()
                        }
                    ),
                ));
                continue;
            }
            let p = wrong(
                n.at,
                format!(
                    "no `{of}` is \"{name}\"{}",
                    if all.len() <= 12 {
                        format!("; there is {}", all.join(", "))
                    } else {
                        String::new()
                    }
                ),
            );
            out.push(match nearest(name, all.iter().map(String::as_str)) {
                Some(n) => p.or(format!("\"{n}\"")),
                None => p,
            });
            continue;
        }
        if let Some(file) = &n.within {
            let p = wrong(
                n.at,
                format!("no function, type or other symbol \"{name}\" is in \"{file}\""),
            );
            out.push(match nearest(name, all.iter().map(String::as_str)) {
                Some(n) => p.or(format!("\"{file}#{n}\"")),
                None => p,
            });
            continue;
        }
        let p = wrong(
            n.at,
            format!(
                "the project has no {} \"{name}\"",
                if path {
                    "file or directory"
                } else {
                    "function, type or other symbol"
                }
            ),
        );
        // The end of a path is what people remember.
        let tail = all
            .iter()
            .find(|p| path && p.ends_with(&format!("/{name}")))
            .map(String::as_str);
        out.push(
            match tail
                .or_else(|| nearest(name.trim_end_matches('/'), all.iter().map(String::as_str)))
            {
                _ if !path && name.contains(['(', '$']) => wrong(
                    n.at,
                    "code stands in backticks, and a function that has it is a set",
                )
                .or(format!("(functions g where `{name}` in g)")),
                Some(n) => p.or(format!("\"{n}\"")),
                None if !path && !name.contains('*') => p.or(format!(
                    "`{name}($$$)` finds calls of what is not part of the project"
                )),
                None => p,
            },
        );
    }
    Ok(out)
}
