//! What ran in tests, by the reports that the project names.

use super::*;
use crate::plan::Source;
use crate::words::*;
use aperture_core::Abilities;

/// Percent of the lines of a function or file that ran.
pub struct Coverage;
impl Supplier for Coverage {
    fn words(&self) -> Words { Words { props: vec![Prop { word: "coverage", of: &["function", "file"], sort: Sort::Number, from: Source::new("coverage", 1), old: None }], ..Default::default() } }
    fn relations<'a>(&self, s: &'a Setting<'a>, db: &mut Database<'a>) {
        db.add(Listed::new("coverage", &["thing", "percent"], move || {
            let c = s.cx.coverage()?;
            Ok(s.graph.nodes().filter(|(_, n)| callable(n) || n.kind == NodeKind::File).map(|(i, n)| (vec![id(i), c.node(&n).map_or(Val::Unknown, |r| Val::Int(r.percent()))], true)).collect())
        }).open(1));
    }
}
