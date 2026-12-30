use crate::check::Checked;
use crate::vocabulary::Supplier;
use std::sync::Arc;

/// Walk resolved relations, including projections and nested sets. A word in
/// a quoted value, variable or revision is never a dependency.
pub(crate) fn current_only(q: &Checked, all: &[Arc<dyn Supplier>]) -> Option<String> {
    use crate::check::{Col, Having};
    use crate::plan::{Cond, Set, Source};
    #[derive(Default)]
    struct Dependencies<'a>(std::collections::BTreeSet<&'a str>);
    impl<'a> Dependencies<'a> {
        fn sources(&mut self, xs: &'a [Source]) {
            self.0.extend(xs.iter().map(|x| x.rel.as_str()));
        }
        fn set(&mut self, s: &'a Set) {
            match s {
                Set::From { rel, .. }
                | Set::Step { rel, .. }
                | Set::Reach { rel, .. }
                | Set::Linked { rel, .. }
                | Set::Cycle { rel, .. } => {
                    self.0.insert(rel);
                }
                Set::Where { set, cond, .. } => {
                    self.set(set);
                    self.cond(cond);
                    return;
                }
                _ => {}
            }
            for part in s.parts() {
                self.set(part);
            }
        }
        fn cond(&mut self, c: &'a Cond) {
            match c {
                Cond::Link { rel, to, .. } => {
                    self.0.insert(rel);
                    self.set(to);
                }
                Cond::Test { from, .. } => self.sources(from),
                Cond::Compare((_, a), _, (_, b), _) => {
                    self.sources(a);
                    self.sources(b);
                }
                Cond::Some(s) | Cond::In(_, s) | Cond::Count(s, ..) => self.set(s),
                Cond::And(cs) | Cond::Or(cs) => {
                    for c in cs {
                        self.cond(c);
                    }
                }
                Cond::Not(x) => self.cond(x),
            }
        }
        fn col(&mut self, c: &'a Col) {
            match c {
                Col::Near { via, .. } => self.sources(via),
                Col::Prop { via, from, .. } => {
                    self.sources(via);
                    self.sources(from);
                }
                Col::List(s) | Col::Count(s) => self.set(s),
                Col::Sum(c) | Col::Max(c) => self.col(c),
                _ => {}
            }
        }
        fn having(&mut self, h: &'a Having) {
            match h {
                Having::Is(c, ..) => self.col(c),
                Having::Not(h) => self.having(h),
                Having::And(v) | Having::Or(v) => {
                    for h in v {
                        self.having(h);
                    }
                }
            }
        }
    }
    let mut deps = Dependencies::default();
    for (_, s) in q.plan.find.iter().chain(&q.plan.define) {
        deps.set(s);
    }
    if let Some(c) = &q.plan.keep {
        deps.cond(c);
    }
    for (_, c) in q.show.iter().chain(&q.group) {
        deps.col(c);
    }
    for (c, _) in &q.sort {
        deps.col(c);
    }
    if let Some(h) = &q.having {
        deps.having(h);
    }
    for n in &q.named {
        deps.set(&n.set);
    }
    if let Some(w) = &q.way {
        deps.0.insert(&w.rel);
        deps.set(&w.from);
        if let Some(s) = &w.avoid {
            deps.set(s);
        }
    }
    deps.0
        .into_iter()
        .find_map(|rel| all.iter().find_map(|a| a.current_only(rel)))
}
