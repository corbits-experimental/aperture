//! Which places may hold the same object, and what a change made through one
//! of its names does to the others.

use super::*;

impl Build<'_> {
    /// An object can have several names, and be inside others. A change made
    /// through one shows through all: follow it back to where the object came
    /// from, since every other name got it from there too.
    pub(super) fn other_names(&mut self, open: &[u32]) {
        let inside = self.bounds.inside;
        let mut o = Objects::new(&self.v, inside);
        let (mut calls, mut backs, callees) = (vec![], vec![], std::mem::take(&mut self.callees));
        let v = &self.v;
        // What calls link, and the node of the call; `NONE` for at any time.
        let mut meets: Vec<(u32, u32, u32)> = vec![];
        // Joints that nothing here looks at, such as what may be thrown out of
        // a function: what comes together only there has not met.
        let mut quiet: Vec<bool> = v.places.iter().map(|p| p.span == HIDDEN).collect();
        let back = Back::new(v);
        let mut todo: Vec<u32> = (0..quiet.len() as u32).filter(|p| !quiet[*p as usize]).collect();
        while let Some(p) = todo.pop() {
            for i in back.leading(p) {
                let l = &v.links[*i as usize];
                if l.how != How::Return && std::mem::take(&mut quiet[l.from as usize]) { todo.push(l.from); }
            }
        }
        let mut aside = vec![];
        for l in &self.v.links {
            if quiet[l.to as usize] { aside.push((l.from, l.to)); continue; }
            match l.how {
                How::Same | How::Kept | How::Keep | How::Outer => o.join(l.from, l.to),
                How::Read | How::Each => { let c = o.inside(l.from); o.join(c, l.to); }
                How::Write => { let mut c = l.to; for _ in &self.v.paths[l.path as usize] { c = o.inside(c); } o.join(l.from, c); }
                How::Spread => { let (a, b) = (o.inside(l.from), o.inside(l.to)); o.join(a, b); }
                // Unseen code can put any of it into any other of it.
                // What a function gives back is all that is known to be in it.
                How::Call if callees.contains(&l.from) => calls.push((l.from, l.to)),
                How::Call => {
                    let mut c = l.to;
                    for _ in &v.paths[l.path as usize] { c = o.inside(c); }
                    meets.push((l.from, c, v.places[l.to as usize].node));
                }
                How::Return => backs.push((l.from, l.to)),
                _ => {}
            }
        }
        // Also what is put where nothing here looks.
        for c in &self.changes {
            if c.open || c.value == NONE { continue; }
            let mut g = c.object;
            for _ in &v.paths[c.path as usize] { g = o.inside(g); }
            o.join(c.value, g);
        }
        for f in &callees { let g = o.top(*f); o.called[g as usize] = true; }
        let mut then = o.clone();
        for (a, b, _) in &meets { o.mix(*a, *b); }
        // What a function gives back meets only where something here can call it.
        loop {
            let before = meets.len();
            backs.retain(|(v, f)| { let g = o.top(*f) as usize; let used = o.called[g] || o.mixed[g]; if used { o.mix(*v, *f); meets.push((*v, *f, NONE)); quiet[*v as usize] = false; } !used });
            aside.retain(|(v, j)| { let used = !quiet[*j as usize]; if used { o.mix(*v, *j); meets.push((*v, *j, NONE)); quiet[*v as usize] = false; } !used });
            calls.retain(|(f, to)| { let held = o.held(*f); if held { o.mix(*f, *to); meets.push((*f, *to, v.places[*to as usize].node)); } !held });
            if before == meets.len() { break; }
        }
        // Which variable leads to each object, if just one does.
        const MANY: u32 = NONE - 1;
        let mut names = vec![NONE; o.up.len()];
        let mut lead = |o: &mut Objects, p: u32, var: u32| {
            let mut g = o.top(p);
            loop {
                let n = &mut names[g as usize];
                let new = if *n == NONE || *n == var { var } else { MANY };
                if *n == new { return; }
                *n = new;
                if o.inner[g as usize] == NONE { return; }
                g = o.top(o.inner[g as usize]);
            }
        };
        for (i, v) in self.vars.iter().enumerate() { for (_, p, _) in &v.sets { lead(&mut o, *p, i as u32); } }
        for p in open { lead(&mut o, *p, MANY); }
        // A loop holds on to what it goes over, and can meet an element again.
        for l in &self.v.links { if l.how == How::Each { lead(&mut o, l.from, MANY); lead(&mut o, l.to, MANY); } }
        let mut changed: Vec<[(u32, u32, u32); 2]> = vec![[NEVER; 2]; o.up.len()];
        let mut changes = std::mem::take(&mut self.changes);
        changes.retain(|c| {
            let mut g = o.top(c.object);
            let shared = |o: &mut Objects, mut g: u32| {
                for _ in 0..if c.open { inside } else { 1 } {
                    // Code that is not here can have put it anywhere, also in itself.
                    if names[g as usize] == MANY || o.mixed[g as usize] { return true; }
                    if o.inner[g as usize] == NONE { return false; }
                    g = o.top(o.inner[g as usize]);
                }
                false
            };
            if c.root != NONE && !c.open && !shared(&mut o, g) { return false; }
            // From when on the object can be other than it was made.
            let place = if c.value == NONE { c.object } else { c.value };
            let when = (self.v.owner[place as usize], self.v.when(place));
            for _ in 0..if c.open { inside } else { 1 } {
                note(&mut changed[g as usize], (c.root, when.0, when.1));
                if o.inner[g as usize] == NONE { break; }
                g = o.top(o.inner[g as usize]);
            }
            c.value != NONE
        });
        // An object put somewhere through one name can be changed through
        // another, so go on until no change leads to a new place.
        let mut seen: rustc_hash::FxHashSet<(u32, u32, u32)> = Default::default();
        let mut wide: Vec<(u32, u32, u32)> = vec![];
        let first = self.firsts(&mut then);
        // Between functions there is no order, so what they share met always.
        loop {
            let before = meets.len();
            meets.retain(|(a, b, at)| {
                let home = if *at == NONE { MIXED } else { then.homes(*a, then.homes(*b, self.v.home[*at as usize])) };
                if home == MIXED { then.mix(*a, *b); }
                home != MIXED
            });
            if before == meets.len() { break; }
        }
        let mut tree = Met { first: then.up.len(), kids: vec![], root: (0..then.up.len() as u32).collect() };
        let base = then.clone();
        // The rest in the order in which it runs: a change shows in what has
        // met by then. What meets later gets it from the call that does it.
        let at = |node: u32| self.v.time.get(node as usize).map_or(0, |t| t.0);
        let time = |p: u32| at(self.v.places[p as usize].node);
        meets.sort_by_key(|m| at(m.2));
        let mut meets = meets.into_iter().peekable();
        changes.sort_by_key(|c| time(c.value));
        changes.retain(|c| {
            while let Some((a, b, _)) = meets.next_if(|m| at(m.2) <= time(c.value)) { then.mix_in(a, b, &mut tree); }
            let g = then.top(c.object);
            let all = c.open || then.mixed[g as usize];
            if all { wide.push((c.value, tree.root[g as usize], c.object)); }
            !all
        });
        for round in 0.. {
            if changes.is_empty() { break; }
            let back = Back::new(&self.v);
            let mut more = vec![];
            changes.retain(|c| {
                let (origins, many) = self.v.origins(&back, c.object, self.bounds.origins);
                if many || round == self.bounds.rounds { wide.push((c.value, base.find(c.object), c.object)); return false; }
                for (p, mut at) in origins {
                    at.extend(self.v.paths[c.path as usize].clone());
                    let path = self.path(&at);
                    if seen.insert((c.value, p, path)) { more.push(Link { from: c.value, to: p, path, how: How::Alias, certain: false }); }
                }
                true
            });
            if more.is_empty() { break; }
            self.v.links.extend(more);
            self.v.seal();
        }
        self.v.echoes = self.v.places.len() as u32;
        self.spread(&base, &tree, &first, wide);
        // Parts and values read from a variable's object belong to it too.
        self.v.root.resize(self.v.places.len(), NONE);
        for l in &self.v.links { if matches!(l.how, How::Read | How::Same) && self.v.root[l.to as usize] == NONE { self.v.root[l.to as usize] = self.v.root[l.from as usize]; } }
        self.v.knot = vec![false; self.v.places.len()];
        for p in std::mem::take(&mut self.stored) {
            let first = o.top(p);
            let mut g = first;
            self.v.knot[p as usize] = (0..inside).any(|_| { if o.inner[g as usize] == NONE { return false; } g = o.top(o.inner[g as usize]); g == first });
        }
        let mut number = vec![0; changed.len()];
        for (g, c) in changed.iter().enumerate() { if *c != [NEVER; 2] { self.v.changes.push(*c); number[g] = self.v.changes.len() as u32; } }
        self.v.changed = (0..o.places as u32).map(|i| number[o.top(i) as usize]).collect();
        self.v.changed.resize(self.v.places.len(), 0);
    }
    /// The places where the objects of a group come in: others in the group
    /// get them from there.
    fn firsts(&self, o: &mut Objects) -> Vec<bool> {
        let mut first = vec![true; o.places];
        for l in &self.v.links { if !matches!(l.how, How::Write | How::Spread | How::Operator | How::Asked | How::Call | How::Return) && l.from != l.to && o.top(l.from) == o.top(l.to) { first[l.to as usize] = false; } }
        first
    }
    /// Changes that can show in every object of a group: they go to one joint,
    /// and from there to where the group's objects come in.
    fn spread(&mut self, o: &Objects, tree: &Met, first: &[bool], mut wide: Vec<(u32, u32, u32)>) {
        if wide.is_empty() { return; }
        wide.sort_unstable();
        wide.dedup();
        let any = self.path(&[ANY]);
        let (mut members, mut holders): (FxHashMap<u32, Vec<u32>>, FxHashMap<u32, Vec<u32>>) = Default::default();
        let plain: rustc_hash::FxHashSet<u32> = std::mem::take(&mut self.plain).into_iter().collect();
        for p in 0..o.places as u32 { if first[p as usize] && !plain.contains(&p) { members.entry(o.find(p)).or_default().push(p); } }
        // What holds a changed object has changed too.
        for g in 0..o.up.len() as u32 { if o.up[g as usize] == g && o.inner[g as usize] != NONE { let c = o.find(o.inner[g as usize]); if c != g { holders.entry(c).or_default().push(g); } } }
        let v = &mut self.v;
        let mut joints: FxHashMap<u32, u32> = Default::default();
        let mut todo: Vec<u32> = vec![];
        let mut joint = |v: &mut Values, todo: &mut Vec<u32>, g: u32| *joints.entry(g).or_insert_with(|| { todo.push(g); v.add(HIDDEN, NONE, 0) });
        let link = |v: &mut Values, from, to, how, path| v.links.push(Link { from, to, path, how, certain: false });
        let calls: FxHashMap<u32, Span> = self.calls.iter().map(|c| (c.place, c.call)).collect();
        for (value, g, object) in wide {
            let j = joint(v, &mut todo, g);
            link(v, value, j, How::AliasCall, 0);
            let Some(call) = calls.get(&value) else { continue };
            let receiver = self.arguments.iter().any(|a| a.call == *call && a.place == object && a.position == Position::Receiver);
            self.touches.push(Touch { call: value, given: object, to: j, path: vec![], exact: false, inside: vec![], receiver });
        }
        while let Some(g) = todo.pop() {
            let from = joint(v, &mut todo, g);
            if let Some(kids) = (g as usize).checked_sub(o.up.len()).map(|i| tree.kids[i]) {
                for k in kids { let j = joint(v, &mut todo, k); link(v, from, j, How::Same, 0); }
                continue;
            }
            for p in members.get(&g).into_iter().flatten() { link(v, from, *p, How::Same, 0); }
            for h in holders.get(&g).into_iter().flatten() { let j = joint(v, &mut todo, *h); link(v, from, j, How::Write, any); }
        }
        v.seal();
    }
}
/// Which groups became one: a number past those of the groups stands for two.
struct Met { first: usize, kids: Vec<[u32; 2]>, /// Of each group as it is now.
    root: Vec<u32> }
/// Remember the first change, and the first through another variable than that.
fn note(x: &mut [(u32, u32, u32); 2], c: (u32, u32, u32)) {
    let i = (x[0] != NEVER && x[0].0 != c.0) as usize;
    let old = x[i];
    x[i] = if old == NEVER { c } else if old.1 != c.1 { (old.0, NONE, 0) } else { (old.0, old.1, old.2.min(c.2)) };
    if i == 1 && old != NEVER && old.0 != c.0 { x[1].0 = NONE; }
}
/// Groups of places that may be one object, and for each group one for all
/// that is in it.
#[derive(Clone)]
struct Objects { places: usize, /// See `INSIDE`.
    inside: u32, up: Vec<u32>, inner: Vec<u32>, /// Given to a call, which can have put any of it anywhere in it.
    mixed: Vec<bool>, /// Has a function that is called.
    called: Vec<bool>, /// The function it is used in, or `MIXED`.
    home: Vec<u32> }
/// Used in several functions.
const MIXED: u32 = NONE - 1;
fn meet(a: u32, b: u32) -> u32 { if a == NONE { b } else if b == NONE || a == b { a } else { MIXED } }
impl Objects {
    fn new(v: &Values, inside: u32) -> Objects {
        let n = v.places.len();
        let home = v.places.iter().zip(&v.owner).map(|(p, o)| if p.span == HIDDEN { NONE } else { *o }).collect();
        Objects { places: n, inside, up: (0..n as u32).collect(), inner: vec![NONE; n], mixed: vec![false; n], called: vec![false; n], home }
    }
    fn find(&self, mut i: u32) -> u32 { while self.up[i as usize] != i { i = self.up[i as usize]; } i }
    fn top(&mut self, mut i: u32) -> u32 { while self.up[i as usize] != i { self.up[i as usize] = self.up[self.up[i as usize] as usize]; i = self.up[i as usize]; } i }
    /// The function of this, all that is in it, and `h`.
    fn homes(&self, i: u32, mut h: u32) -> u32 {
        let mut g = self.find(i);
        for _ in 0..self.inside {
            h = meet(h, self.home[g as usize]);
            if self.inner[g as usize] == NONE { break; }
            g = self.find(self.inner[g as usize]);
        }
        h
    }
    fn mix(&mut self, a: u32, b: u32) { self.mix_in(a, b, &mut Met { first: 0, kids: vec![], root: vec![] }) }
    fn mix_in(&mut self, a: u32, b: u32, tree: &mut Met) {
        self.join_in(a, b, tree);
        let c = self.inside(b);
        self.join_in(c, b, tree);
        let g = self.top(b);
        self.mixed[g as usize] = true;
    }
    fn held(&mut self, i: u32) -> bool { let g = self.top(i); self.inner[g as usize] != NONE }
    fn inside(&mut self, i: u32) -> u32 {
        let g = self.top(i) as usize;
        if self.inner[g] == NONE {
            self.inner[g] = self.up.len() as u32;
            self.up.push(self.inner[g]);
            self.inner.push(NONE);
            self.mixed.push(false);
            self.called.push(false);
            self.home.push(NONE);
        }
        self.inner[g]
    }
    fn join(&mut self, a: u32, b: u32) { self.join_in(a, b, &mut Met { first: 0, kids: vec![], root: vec![] }) }
    fn join_in(&mut self, a: u32, b: u32, tree: &mut Met) {
        let mut todo = vec![(a, b)];
        while let Some((a, b)) = todo.pop() {
            let (a, b) = (self.top(a), self.top(b));
            if a == b { continue; }
            self.up[a as usize] = b;
            let (i, j) = (a as usize, b as usize);
            self.mixed[j] |= self.mixed[i];
            self.called[j] |= self.called[i];
            self.home[j] = meet(self.home[i], self.home[j]);
            tree.join(i, j);
            match (self.inner[i], self.inner[j]) { (NONE, _) => {} (x, NONE) => self.inner[j] = x, (x, y) => todo.push((x, y)) }
        }
    }
}
impl Met {
    /// Group `a` becomes part of `b`. Groups newer than the tree are empty.
    fn join(&mut self, a: usize, b: usize) {
        let Some(x) = self.root.get(a).copied() else { return };
        let y = self.root.get(b).copied().unwrap_or(NONE);
        if self.root.len() <= b { self.root.resize(b + 1, NONE); }
        self.root[b] = if x == NONE { y } else if y == NONE { x } else { self.kids.push([x, y]); (self.first + self.kids.len() - 1) as u32 };
    }
}
