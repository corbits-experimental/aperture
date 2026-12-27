//! Who calls a function, or what it calls, level by level.

use aperture_model::*;
use aperture_store_api::Direction;
use rustc_hash::FxHashSet;

// How a call is known: linked, by dynamic dispatch, or guessed from a name.
const BY_TYPE: &str = " (dynamic dispatch)";
const GUESS: &str = " (a guess from the name)";

struct Found { i: usize, /// Whom this was found from.
    up: usize, may: &'static str, lines: Vec<u32>, below: Vec<usize>, /// What is below it stands elsewhere.
    again: bool, recurs: bool, left_out: usize }

pub(crate) struct CallTree<'g> { g: &'g CodeGraph, dispatch: &'g Dispatch, dir: Direction, all: Vec<Found> }

impl<'g> CallTree<'g> {
    pub fn new(g: &'g CodeGraph, dispatch: &'g Dispatch, dir: Direction, start: usize) -> Self {
        CallTree { g, dispatch, dir, all: vec![Found { i: start, up: 0, may: "", lines: vec![], below: vec![], again: false, recurs: false, left_out: 0 }] }
    }
    /// Calls that lead one level further, those with the same end in a row:
    /// the end, how it is known, and the line of the call.
    fn next(&self, i: usize) -> Vec<(usize, &'static str, u32)> {
        let (g, v) = (self.g, self.dispatch);
        let told = |e: &Edge<'_>| if e.confidence() > Confidence::Heuristic { "" } else { GUESS };
        let callers = |i: usize| g.inc(i).filter(|e| e.0.kind == EdgeKind::Calls);
        let mut next: Vec<_> = match self.dir {
            Direction::In => callers(i).map(|(e, j)| (j, told(&e), e.line)).chain(v.above(i).flat_map(callers).map(|(e, j)| (j, BY_TYPE, e.line))).collect(),
            Direction::Out => g.out(i).filter(|e| e.0.kind == EdgeKind::Calls).flat_map(|(e, j)| std::iter::once((j, told(&e), 0)).chain(v.below(j).map(|o| (o, BY_TYPE, 0)))).collect(),
        };
        next.sort_by_key(|(j, may, line)| (g.at(*j).path().to_string(), g.at(*j).start, *j, *may, *line));
        next.dedup();
        next
    }
    /// Adds at most `limit` calls in at most `depth` levels: whether there
    /// were more, and how many of the last level go on further down.
    ///
    /// Step by step, and what is known before guesses, so that a limit leaves
    /// out what is furthest and least certain.
    pub fn grow(&mut self, depth: u32, limit: usize) -> (bool, usize) {
        let (mut level, mut left, mut cut) = (vec![0], limit, false);
        let mut seen: FxHashSet<usize> = [self.all[0].i].into_iter().collect();
        for _ in 0..depth.min(32) {
            let found: Vec<Found> = level.iter().flat_map(|up| self.below(*up)).collect();
            let known = found.iter().filter(|f| f.may != GUESS).count();
            let (mut sure, mut guessed) = (left.min(known), left.saturating_sub(known));
            level.clear();
            for mut f in found {
                let (up, at) = (f.up, self.all.len());
                let room = if f.may == GUESS { &mut guessed } else { &mut sure };
                if *room == 0 { cut = true; self.all[up].left_out += 1; continue; }
                (*room, left) = (*room - 1, left - 1);
                f.recurs = self.is_within(f.i, up);
                f.again = !f.recurs && !seen.insert(f.i);
                self.all[up].below.push(at);
                if !f.recurs && !f.again { level.push(at); }
                self.all.push(f);
            }
        }
        (cut, level.iter().filter(|up| { let i = self.all[**up].i; self.next(i).iter().any(|n| n.0 != i) }).count())
    }
    fn below(&self, up: usize) -> Vec<Found> {
        self.next(self.all[up].i).chunk_by(|a, b| a.0 == b.0).map(|same| {
            let (i, may, line) = same[0];
            let mut lines: Vec<u32> = same.iter().map(|x| x.2).filter(|l| *l != line).collect();
            lines.sort_unstable();
            lines.dedup();
            lines.insert(0, line);
            Found { i, up, may, lines, below: vec![], again: false, recurs: false, left_out: 0 }
        }).collect()
    }
    /// Whether `i` is what stands at `at`, or anything above that.
    fn is_within(&self, i: usize, mut at: usize) -> bool {
        loop { if self.all[at].i == i { return true; } if at == 0 { return false; } at = self.all[at].up; }
    }
    /// `told`: what has been shown before.
    pub fn shown(&self, at: usize, told: &mut FxHashSet<usize>) -> TreeNode {
        let (f, r) = (&self.all[at], self.g.at(self.all[at].i));
        let mut label = if r.qname().is_empty() { r.name() } else { r.qname() }.to_string();
        if f.recurs { label.push_str(" (recursive)"); } else if f.again { label.push_str(if told.contains(&f.i) { " (shown above)" } else { " (shown below)" }); } else { told.insert(f.i); }
        label.push_str(f.may);
        if f.lines.len() > 1 { label.push_str(&format!(" (also in line {})", f.lines[1..].iter().map(u32::to_string).collect::<Vec<_>>().join(", "))); }
        if f.left_out > 0 { label.push_str(&format!(" ({} more not shown)", f.left_out)); }
        // Whoever looks for a call wants its line, not that of the function around it.
        let line = f.lines.first().copied().filter(|l| *l > 0).unwrap_or(r.line);
        TreeNode { label, size: 1.0, color: 0.0, at: Some(Location { id: Some(r.id), path: r.path().to_string(), line }), children: f.below.iter().map(|b| self.shown(*b, told)).collect() }
    }
}
