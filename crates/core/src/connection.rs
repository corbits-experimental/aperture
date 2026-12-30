//! What one part of a project uses of another: which names, from where, and
//! how often.

use crate::dependence::InnerTests;
use aperture_model::*;
use aperture_module_api::*;
use std::collections::{BTreeMap, BTreeSet};

/// One name that one file uses.
pub struct Used { /// The name and the file, as positions in the graph.
    pub name: u32, pub by: u32, pub line: u32, pub times: u32, /// False if every one of these uses was guessed.
    pub sure: bool }
#[derive(Default)]
pub struct Connection {
    pub uses: Vec<Used>,
    /// Names that only test code uses, when that does not count.
    pub tests: usize,
    /// Pairs of files where one imports the other and uses no name of it that
    /// is known, as where it only passes one on.
    pub unused: usize,
}
impl Connection {
    /// Files that are used: for certain, and at most.
    pub fn files(&self, g: &CodeGraph) -> (usize, usize) {
        let of = |sure: bool| self.uses.iter().filter(|u| u.sure || !sure).map(|u| g.at(u.name as usize).path()).collect::<BTreeSet<_>>().len();
        (of(true), of(false))
    }
}
/// What files that `from` accepts use of those that `to` accepts, by path. A
/// file's use of itself is none.
pub fn connection(cx: &AnalysisContext, from: &dyn Fn(&str) -> bool, to: &dyn Fn(&str) -> bool, tests: bool) -> Result<Connection> {
    let g = cx.graph()?;
    let inner = InnerTests::new(&g, cx.tests);
    let mut files: BTreeMap<&str, u32> = BTreeMap::new();
    for (i, n) in g.files().filter(|(_, n)| from(n.path())) { files.insert(n.path(), i as u32); }
    let mut all: BTreeMap<(u32, u32), Used> = BTreeMap::new();
    // One place can use several definitions that are one thing, such as the
    // rules for one class of a style sheet.
    let mut met: BTreeSet<(&str, u32, &str, &str, &str)> = BTreeSet::new();
    let (mut of_tests, mut tied, mut imports) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    for (i, n) in g.nodes().filter(|(_, n)| n.kind != NodeKind::Package) {
        let Some(&by) = files.get(n.path()) else { continue };
        for (e, j) in g.out(i) {
            let t = g.at(j);
            if t.path() == n.path() || !to(t.path()) { continue; }
            let test = cx.tests.file(n.path()) || inner.has(e.path(), e.start, e.end);
            if test && !tests { if t.kind == NodeKind::Symbol && e.kind.is_use() && e.detail() != "import" { of_tests.insert(j as u32); } continue; }
            if e.kind == EdgeKind::Imports { imports.insert((by, t.path())); continue; }
            if !e.kind.is_use() || e.detail() == "import" { continue; }
            // A module as a whole says nothing of what is used in it.
            if t.kind != NodeKind::Symbol { continue; }
            tied.insert((by, t.path()));
            if !met.insert((e.path(), e.start, t.path(), t.qname(), t.sub())) { continue; }
            let u = all.entry((j as u32, by)).or_insert(Used { name: j as u32, by, line: e.line, times: 0, sure: false });
            u.times += 1;
            u.line = u.line.min(e.line);
            u.sure |= e.confidence() > Confidence::Heuristic;
        }
    }
    for (j, _) in all.keys() { of_tests.remove(j); }
    Ok(Connection { uses: all.into_values().collect(), tests: of_tests.len(), unused: imports.difference(&tied).count() })
}
