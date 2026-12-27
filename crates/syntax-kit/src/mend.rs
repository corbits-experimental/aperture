//! One unfinished line can make a parser misread the lines after it: in
//! `fn half(a:` the next function becomes the type of `a`. Without that line
//! the rest is what it always was, so it is left out where that helps. The
//! tree says so by its included ranges, and all positions stay the same.

use crate::Tree;
use aperture_module_api::tree_sitter::{Node, Parser, Point, Range};
use rustc_hash::FxHashSet;

/// Parses that one file may cost, and how long it may be for that.
const TRIES: usize = 16;
const LONG: usize = 400_000;

/// Where errors begin, in order.
fn errors(t: &Tree) -> Vec<usize> {
    let mut out = vec![];
    let mut todo = vec![t.root_node()];
    while let Some(n) = todo.pop() {
        if n.is_error() || n.is_missing() { out.push(n.start_byte()); }
        if n.has_error() { todo.extend((0..n.child_count()).rev().filter_map(|i| n.child(i))); }
    }
    out.sort_unstable();
    out
}
/// What is said of the other lines.
fn beside(t: &Tree, row: usize) -> FxHashSet<(u16, usize, usize)> {
    let mut out = FxHashSet::default();
    // The whole is no gain by itself.
    let root = t.root_node();
    let mut todo: Vec<Node> = vec![root];
    while let Some(n) = todo.pop() {
        if n.id() != root.id() && n.is_named() && !n.is_error() && n.start_position().row != row && n.end_position().row != row { out.insert((n.kind_id(), n.start_byte(), n.end_byte())); }
        todo.extend((0..n.child_count()).filter_map(|i| n.child(i)));
    }
    out
}

/// Lines by where they start and end, without the end itself.
struct Lines<'a> { src: &'a str, at: Vec<usize> }
impl Lines<'_> {
    fn row(&self, byte: usize) -> usize { self.at.partition_point(|a| *a <= byte) - 1 }
    fn text(&self, row: usize) -> &str { self.src[self.at[row]..].split('\n').next().unwrap_or("").trim_end_matches('\r') }
    fn full(&self, row: usize) -> bool { !self.text(row).trim().is_empty() }
    /// The lines that may be to blame for an error at `byte`: its own, the one
    /// before, and the one with a bracket that is still open there.
    fn suspects(&self, byte: usize) -> Vec<usize> {
        let row = self.row(byte);
        let mut v = vec![row];
        v.extend((0..row).rev().take(20).find(|r| self.full(*r)));
        let (mut open, from) = (0, self.at[row.saturating_sub(20)]);
        let start = byte.min(self.src.len());
        for (i, c) in self.src.as_bytes()[from..start].iter().enumerate().rev() {
            match c { b')' | b']' | b'}' => open += 1, b'(' | b'[' | b'{' if open == 0 => { v.push(self.row(from + i)); break; } b'(' | b'[' | b'{' => open -= 1, _ => {} }
        }
        let mut seen = vec![];
        v.retain(|r| self.full(*r) && !seen.contains(r) && { seen.push(*r); true });
        v
    }
    /// All but these lines, which are in order.
    fn without(&self, rows: &[usize]) -> Vec<Range> {
        let mut out = vec![];
        let (mut from, mut point) = (0, Point { row: 0, column: 0 });
        for r in rows {
            let (a, n) = (self.at[*r], self.text(*r).len());
            if a > from { out.push(Range { start_byte: from, end_byte: a, start_point: point, end_point: Point { row: *r, column: 0 } }); }
            (from, point) = (a + n, Point { row: *r, column: n });
        }
        out.push(Range { start_byte: from, end_byte: usize::MAX, start_point: point, end_point: Point { row: usize::MAX, column: usize::MAX } });
        out
    }
}

/// Lines that end in a dot, where a name is still to be written: `cup.` before
/// `cup.shut()` reads as `cup.cup.shut()`, which is no error. What goes on in
/// the next line stands further in than where it began.
fn unfinished(src: &str, tree: &Tree) -> Vec<usize> {
    let mut out = vec![];
    for (dot, _) in src.match_indices('.') {
        let after = src[dot + 1..].trim_start_matches([' ', '\t', '\r']);
        if !after.starts_with('\n') || !src[..dot].ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | ')' | ']' | '?')) { continue; }
        let start = src[..dot].rfind('\n').map_or(0, |i| i + 1);
        let deep = |l: &str| l.len() - l.trim_start().len();
        let own = deep(&src[start..dot]);
        let Some(next) = after.lines().find(|l| !l.trim().is_empty()) else { continue };
        if deep(next) > own || !next.trim_start().starts_with(|c: char| c.is_alphabetic() || matches!(c, '_' | '$')) { continue; }
        // Nor does it begin here: `a().` in the middle of several.
        if src[..start].trim_end().ends_with('.') { continue; }
        let is_dot = tree.root_node().descendant_for_byte_range(dot, dot + 1).is_some_and(|n| !n.is_named() && matches!(n.kind(), "." | "?."));
        if is_dot { out.push(src[..start].matches('\n').count()); }
    }
    out
}

pub fn mend(p: &mut Parser, src: &str, mut tree: Tree) -> Tree {
    if src.len() > LONG { return tree; }
    let mut without = unfinished(src, &tree);
    if without.is_empty() && !tree.root_node().has_error() { return tree; }
    let lines = Lines { src, at: std::iter::once(0).chain(src.match_indices('\n').map(|(i, _)| i + 1)).collect() };
    let (mut tries, mut from) = (TRIES, 0);
    let mut bad = errors(&tree);
    if !without.is_empty() {
        let t = p.set_included_ranges(&lines.without(&without)).ok().and_then(|_| p.parse(src, None)).map(|t| (errors(&t), t));
        match t { Some((e, t)) if e.len() <= bad.len() => (tree, bad) = (t, e), _ => without.clear() }
    }
    while let Some(at) = bad.iter().copied().find(|b| *b >= from) {
        from = at + 1;
        let mut best: Option<(usize, Tree, Vec<usize>)> = None;
        for row in lines.suspects(at) {
            if tries == 0 || without.contains(&row) { continue; }
            tries -= 1;
            let mut rows = without.clone();
            rows.push(row);
            rows.sort_unstable();
            if p.set_included_ranges(&lines.without(&rows)).is_err() { continue; }
            let Some(t) = p.parse(src, None) else { continue };
            let left = errors(&t);
            if left.len() < best.as_ref().map_or(bad.len(), |b| b.2.len()) { best = Some((row, t, left)); }
        }
        if let Some((row, t, left)) = best && !beside(&t, row).is_subset(&beside(&tree, row)) {
            without.push(row);
            without.sort_unstable();
            (tree, bad, from) = (t, left, at.saturating_sub(1).min(lines.at[row]));
        }
        if tries == 0 { break; }
    }
    let _ = p.set_included_ranges(&[]);
    tree
}
