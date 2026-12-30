//! Classify supported plans and their reusable inputs.
use super::{Arc, Cond, Plan, Set, Source, Supplier, Test, Val};
#[derive(Default)]
pub(super) struct Reads<'a> {
    pub(super) global: bool,
    pub(super) owner: &'a str,
    pub(super) target: Option<&'a str>,
    pub(super) reach: Vec<(&'a str, bool)>,
    pub(super) equality: Option<(&'a Source, &'a Source)>,
    pub(super) edges: Vec<(&'a str, bool)>,
    pub(super) local: [Vec<Local<'a>>; 2],
}
pub(super) enum Local<'a> {
    Value(&'a Source),
    Exists(&'a str, bool),
    SelfLink(&'a str, bool),
    Property(&'a Source, &'a Test),
}

fn kind(set: &Set) -> Option<&str> {
    let Set::From {
        rel,
        tests,
        take: 0,
    } = set
    else {
        return None;
    };
    let [(1, Test::Is(Val::Text(t)))] = tests.as_slice() else {
        return None;
    };
    (rel == "things" && matches!(t.as_ref(), "file" | "function" | "type")).then_some(t)
}

impl<'a> Reads<'a> {
    pub(super) fn compile(p: &'a Plan, inputs: &[Arc<dyn Supplier>]) -> Option<Self> {
        if !p.define.is_empty() || !(1..=2).contains(&p.find.len()) {
            return None;
        }
        let owner = kind(&p.find[0].1)?;
        let mut reads = Self {
            owner,
            ..Default::default()
        };
        let mut target = None;
        if let Some((name, set)) = p.find.get(1) {
            reads.target = Some(kind(set)?);
            target = Some(name.as_str());
        }
        let safe = |rel: &str| inputs.iter().any(|s| s.reproducible(rel));
        let mut todo: Vec<_> = p.keep.iter().map(|c| (c, true)).collect();
        let mut bounded = p.find.len() == 1;
        while let Some((c, positive)) = todo.pop() {
            let side = |v: &str| {
                if v == p.find[0].0 {
                    Some(0)
                } else if Some(v) == target {
                    Some(1)
                } else {
                    None
                }
            };
            match c {
                // A correlated filter has the same dependency domain as a
                // two-variable find. Its threshold and negation remain in
                // the original plan; only a mandatory inner link bounds it.
                Cond::Count(set, ..) | Cond::Some(set) if matches!(&**set, Set::Where { .. }) => {
                    let Set::Where { set, var, cond } = &**set else {
                        unreachable!()
                    };
                    if target.is_some() || p.find[0].0 == *var || !reads.reach.is_empty() {
                        return None;
                    }
                    target = Some(var);
                    reads.target = Some(kind(set)?);
                    bounded = false;
                    todo.push((cond, true));
                }
                Cond::And(cs) => todo.extend(cs.iter().map(|c| (c, positive))),
                Cond::Or(cs) => todo.extend(cs.iter().map(|c| (c, false))),
                Cond::In(var, set) => match set.as_ref() {
                    Set::Var(v) => {
                        side(var)?;
                        side(v)?;
                    }
                    Set::Reach {
                        rel,
                        back,
                        of,
                        avoid: None,
                        ..
                    } if safe(rel) => {
                        let Set::Var(source) = of.as_ref() else {
                            return None;
                        };
                        let i = side(source)?;
                        if reads.target.is_some()
                            && (side(var)? == i || reads.target != Some(owner))
                        {
                            return None;
                        }
                        reads.reach.push((rel, *back ^ (i == 1)));
                        bounded |= positive;
                    }
                    _ => return None,
                },
                Cond::Compare((x, a), op, (y, b), offset) => {
                    let ([a], [b]) = (a.as_slice(), b.as_slice()) else {
                        return None;
                    };
                    if ![a, b]
                        .iter()
                        .all(|src| src.key == 0 && src.with.is_empty() && safe(&src.rel))
                    {
                        return None;
                    }
                    let (i, j) = (side(x)?, side(y)?);
                    reads.local[i].push(Local::Value(a));
                    reads.local[j].push(Local::Value(b));
                    if positive && i != j && *op == crate::plan::Op::Eq && *offset == 0 {
                        reads.equality = Some(if i == 0 { (a, b) } else { (b, a) });
                    }
                }
                Cond::Not(inner) => todo.push((inner, false)),
                Cond::Link { var, rel, back, to }
                    if safe(rel) || rel == "inside" || rel == "memberof" =>
                {
                    let Set::Var(other) = &**to else { return None };
                    let i = side(var)?;
                    if i == side(other)? {
                        reads.local[i].push(Local::SelfLink(rel, *back));
                        continue;
                    }
                    reads.edges.push((rel, *back ^ (i == 1)));
                    bounded |= positive;
                }
                Cond::Some(set) => {
                    let (Set::Step { rel, back, of }
                    | Set::Reach {
                        rel,
                        back,
                        of,
                        start: false,
                        avoid: None,
                    }) = &**set
                    else {
                        return None;
                    };
                    let Set::Var(var) = &**of else { return None };
                    if !safe(rel) {
                        return None;
                    }
                    reads.local[side(var)?].push(Local::Exists(rel, *back));
                }
                Cond::Test { var, from, test } => {
                    let [source] = from.as_slice() else {
                        return None;
                    };
                    if source.key != 0 || !source.with.is_empty() || !safe(&source.rel) {
                        return None;
                    }
                    reads.local[side(var)?].push(Local::Property(source, test));
                }
                _ => return None,
            }
        }
        reads.global = !bounded;
        Some(reads)
    }
}

pub(in crate::vocabulary) fn graph_only(p: &Plan, inputs: &[Arc<dyn Supplier>]) -> bool {
    let Some(reads) = Reads::compile(p, inputs) else {
        return false;
    };
    reads.local_to(inputs, |p, r| p.graph_local(r))
}
pub(in crate::vocabulary) fn supported(p: &Plan, inputs: &[Arc<dyn Supplier>]) -> bool {
    Reads::compile(p, inputs).is_some()
}

impl Reads<'_> {
    fn local_to(
        &self,
        inputs: &[Arc<dyn Supplier>],
        eligible: impl Fn(&dyn Supplier, &str) -> bool,
    ) -> bool {
        let safe = |rel: &str| rel == "inside" || inputs.iter().any(|p| eligible(p.as_ref(), rel));
        self.edges.iter().chain(&self.reach).all(|(r, _)| safe(r))
            && self.local.iter().flatten().all(|r| match r {
                Local::Exists(r, _) | Local::SelfLink(r, _) => safe(r),
                Local::Property(src, _) | Local::Value(src) => src.rel == "things",
            })
    }
    pub(super) fn uses_imports(&self) -> bool {
        self.edges
            .iter()
            .chain(&self.reach)
            .any(|(r, _)| *r != "inside")
            || self
                .local
                .iter()
                .flatten()
                .any(|l| matches!(l, Local::Exists(..) | Local::SelfLink(..)))
    }
    pub(super) fn import_local(&self, inputs: &[Arc<dyn Supplier>]) -> bool {
        self.local_to(inputs, |p, r| p.import_filter(r).is_some())
    }
}
