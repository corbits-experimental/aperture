//! Links from thing to thing, of which a project has millions. A link that
//! may lead to any one of many is written once for all of them, by way of a
//! *hub*: writing each out would take thousands of times as much, and so
//! would walking them one after the other.

use crate::sets::{Bits, Found};
use aperture_model::{Progress, Result, strongly_connected};
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};

/// Marks on the number at the end of a link: a hub, or a thing by a guess.
const HUB: u32 = 1 << 31;
const GUESS: u32 = 1 << 30;

/// Links before they are put in order.
#[derive(Default)]
pub struct Draft { /// From, to, and whether it is certain.
    pub links: Vec<(u32, u32, bool)>, /// Every hub below this number.
    pub hubs: u32, /// From things to hubs, and from hubs to what each may mean.
    pub into: Vec<(u32, u32)>, pub out: Vec<(u32, u32)>, /// What no hub leads to from here.
    pub except: FxHashSet<(u32, u32)>, /// Drop what links to itself.
    pub apart: bool }
impl Draft {
    pub fn certain(links: impl IntoIterator<Item = (u32, u32)>) -> Draft { Draft { links: links.into_iter().map(|(a, b)| (a, b, true)).collect(), ..Default::default() } }
    pub fn guessed(links: impl IntoIterator<Item = (u32, u32, bool)>) -> Draft { Draft { links: links.into_iter().collect(), ..Default::default() } }
    pub fn join(&mut self, o: Draft) {
        self.links.extend(o.links);
        self.into.extend(o.into.iter().map(|(a, h)| (*a, h + self.hubs)));
        self.out.extend(o.out.iter().map(|(h, b)| (h + self.hubs, *b)));
        self.except.extend(o.except);
        self.hubs += o.hubs;
    }
    pub fn done(mut self) -> Net {
        self.links.par_sort_unstable_by_key(|l| (l.0, l.1, !l.2));
        self.links.dedup_by_key(|l| (l.0, l.1));
        if self.apart { self.links.retain(|l| l.0 != l.1); }
        for v in [&mut self.into, &mut self.out] { v.par_sort_unstable(); v.dedup(); }
        let meant = Side::new(self.out.iter().copied());
        self.into.retain(|(_, h)| !meant.of(*h).is_empty());
        let by = Side::new(self.into.iter().map(|(a, h)| (*h, *a)));
        let end = |i: u32, sure: bool| if sure { i } else { i | GUESS };
        let out = Side::new(self.links.iter().map(|l| (l.0, end(l.1, l.2))).chain(self.into.iter().map(|(a, h)| (*a, h | HUB))));
        let inc = Side::new(self.links.iter().map(|l| (l.1, end(l.0, l.2))).chain(self.out.iter().filter(|(h, _)| !by.of(*h).is_empty()).map(|(h, b)| (*b, h | HUB))));
        let all = self.links.len() as f64 + (0..self.hubs).map(|h| by.of(h).len() as f64 * meant.of(h).len() as f64).sum::<f64>();
        Net { some: [out.some(), inc.some()], ways: [out, inc], hubs: [meant, by], all, apart: self.apart, except: self.except }
    }
}

/// What each number is linked to, one list after the other.
struct Side { starts: Vec<u32>, to: Vec<u32> }
impl Side {
    fn new(links: impl Iterator<Item = (u32, u32)> + Clone) -> Side {
        let mut starts: Vec<u32> = vec![0];
        for (a, _) in links.clone() { let a = a as usize + 1; if a >= starts.len() { starts.resize(a + 1, 0); } starts[a] += 1; }
        for i in 1..starts.len() { starts[i] += starts[i - 1]; }
        let mut to = vec![0; *starts.last().expect("never empty") as usize];
        let mut next = starts.clone();
        for (a, b) in links { let n = &mut next[a as usize]; to[*n as usize] = b; *n += 1; }
        Side { starts, to }
    }
    #[inline]
    fn of(&self, i: u32) -> &[u32] { let i = i as usize; if i + 1 < self.starts.len() { &self.to[self.starts[i] as usize..self.starts[i + 1] as usize] } else { &[] } }
    /// Numbers that are linked to anything.
    fn some(&self) -> f64 { self.starts.windows(2).filter(|w| w[0] < w[1]).count() as f64 }
}
pub struct Net { /// Forwards and back.
    ways: [Side; 2], hubs: [Side; 2], some: [f64; 2], all: f64, apart: bool, except: FxHashSet<(u32, u32)> }

/// Hubs that a walk has been to, each with what it kept back there because it
/// does not follow from the thing that it came from.
#[derive(Default)]
pub struct Seen(FxHashMap<u32, Vec<u32>>);

impl Net {
    fn not(&self, i: u32, j: u32, back: bool) -> bool { self.apart && i == j || !self.except.is_empty() && self.except.contains(&if back { (j, i) } else { (i, j) }) }
    /// What one thing is linked to, and whether that is certain.
    pub fn each(&self, i: u32, back: bool, take: &mut dyn FnMut(u32, bool)) {
        for t in self.ways[back as usize].of(i) {
            if t & HUB == 0 { take(t & !GUESS, t & GUESS == 0); } else { for j in self.hubs[back as usize].of(t & !HUB) { if !self.not(i, *j, back) { take(*j, false); } } }
        }
    }
    /// The same, less what this walk was already given by the same hub.
    pub fn spread(&self, i: u32, back: bool, seen: &mut Seen, take: &mut dyn FnMut(u32, bool)) {
        for t in self.ways[back as usize].of(i) {
            if t & HUB == 0 { take(t & !GUESS, t & GUESS == 0); continue; }
            match seen.0.get_mut(t) {
                Some(kept) => kept.retain(|j| { let still = self.not(i, *j, back); if !still { take(*j, false); } still }),
                None => { let mut kept = vec![]; for j in self.hubs[back as usize].of(t & !HUB) { if self.not(i, *j, back) { kept.push(*j); } else { take(*j, false); } } seen.0.insert(*t, kept); }
            }
        }
    }
    /// Which of `these` are linked to one of `to`.
    pub fn linked(&self, these: &Bits, back: bool, to: &Found) -> Found {
        let mut out = Found::default();
        // Two that each hub leads to: hardly anything keeps back both.
        let mut first: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
        for i in these.iter() {
            for t in self.ways[back as usize].of(i) {
                if t & HUB == 0 { let j = t & !GUESS; if to.may.has(j) { out.add(i, t & GUESS == 0 && to.yes.has(j)); } continue; }
                if out.may.has(i) { continue; }
                let all = || self.hubs[back as usize].of(t & !HUB).iter().copied().filter(|j| to.may.has(*j));
                let two = first.entry(*t).or_insert_with(|| all().take(2).collect());
                if two.iter().any(|j| !self.not(i, *j, back)) || two.len() == 2 && all().any(|j| !self.not(i, j, back)) { out.add(i, false); }
            }
        }
        out
    }
    /// Which of these can come back to themselves.
    pub fn cycle(&self, set: &Found) -> Found {
        // Things, then the hubs they lead to, each with a place of its own.
        let mut at: FxHashMap<u32, u32> = set.may.iter().enumerate().map(|(p, i)| (i, p as u32)).collect();
        let mut all: Vec<u32> = set.may.iter().collect();
        let (mut sure, mut any): (Vec<Vec<u32>>, Vec<Vec<u32>>) = (vec![], vec![]);
        let mut k = 0;
        while k < all.len() {
            let i = all[k];
            let mut place = |t: u32| *at.entry(t).or_insert_with(|| { all.push(t); all.len() as u32 - 1 });
            let (mut a, mut b) = (vec![], vec![]);
            if i & HUB != 0 { b.extend(self.hubs[0].of(i & !HUB).iter().map(|j| place(*j))); } else {
                for t in self.ways[0].of(i) { let p = place(if t & HUB != 0 { *t } else { t & !GUESS }); b.push(p); if t & (HUB | GUESS) == 0 { a.push(p); } }
            }
            sure.push(a);
            any.push(b);
            k += 1;
        }
        let on = |adj: &Vec<Vec<u32>>| -> Bits {
            strongly_connected(adj).iter().filter(|c| {
                let things = c.iter().filter(|p| all[**p as usize] & HUB == 0).count();
                things > 1 || things == 1 && !self.apart && (c.len() > 1 || adj[c[0] as usize].contains(&c[0]))
            }).flatten().map(|p| all[*p as usize]).filter(|i| i & HUB == 0).collect()
        };
        Found { yes: set.yes.and(&on(&sure)), may: set.may.and(&on(&any)), more: set.more, ..Default::default() }
    }
    /// How many of `to`, or of all, each of `these` leads to in one step or
    /// more: for certain, and possibly. `None` if that has to be walked.
    pub fn reached(&self, these: &[u32], back: bool, to: Option<&Found>, progress: &Progress) -> Result<Option<Vec<(usize, usize)>>> {
        // What a hub leads to depends on who comes to it, if something is kept
        // back: that is written out, unless it is too much.
        let own: FxHashSet<u32> = self.except.iter().map(|(a, b)| if back { *b } else { *a }).collect();
        let long: usize = own.iter().flat_map(|i| self.ways[back as usize].of(*i)).filter(|t| **t & HUB != 0).map(|t| self.hubs[back as usize].of(t & !HUB).len()).sum();
        if long as f64 > self.all.max(1e6) { return Ok(None); }
        let mut at: FxHashMap<u32, u32> = these.iter().enumerate().map(|(p, i)| (*i, p as u32)).collect();
        let mut all = these.to_vec();
        let (mut sure, mut any): (Vec<Vec<u32>>, Vec<Vec<u32>>) = (vec![], vec![]);
        let mut k = 0;
        while k < all.len() {
            if k & 4095 == 0 { progress.check()?; }
            let i = all[k];
            let mut place = |t: u32| *at.entry(t).or_insert_with(|| { all.push(t); all.len() as u32 - 1 });
            let (mut a, mut b) = (vec![], vec![]);
            if i & HUB != 0 { b.extend(self.hubs[back as usize].of(i & !HUB).iter().map(|j| place(*j))); } else {
                for t in self.ways[back as usize].of(i) {
                    if t & HUB != 0 && own.contains(&i) { b.extend(self.hubs[back as usize].of(t & !HUB).iter().filter(|j| !self.not(i, **j, back)).map(|j| place(*j))); continue; }
                    let p = place(if t & HUB != 0 { *t } else { t & !GUESS });
                    b.push(p);
                    if t & (HUB | GUESS) == 0 { a.push(p); }
                }
            }
            sure.push(a);
            any.push(b);
            k += 1;
        }
        let count = |adj: &Vec<Vec<u32>>, of: Option<&Bits>| -> Result<Vec<usize>> {
            let counts: Vec<bool> = all.iter().map(|i| i & HUB == 0 && of.is_none_or(|o| o.has(*i))).collect();
            let mut n: Vec<usize> = aperture_core::reach::reached(adj, &counts, progress)?.into_iter().take(these.len()).map(|n| n as usize).collect();
            // A thing leads to itself only by way of others, or by a link.
            for c in strongly_connected(adj) {
                let things = c.iter().filter(|p| all[**p as usize] & HUB == 0).count();
                if things > 1 || things == 1 && !self.apart && (c.len() > 1 || adj[c[0] as usize].contains(&c[0])) { continue; }
                for p in c { if let Some(n) = n.get_mut(p as usize) && counts[p as usize] { *n -= 1; } }
            }
            Ok(n)
        };
        let (yes, may) = (count(&sure, to.map(|t| &t.yes))?, count(&any, to.map(|t| &t.may))?);
        Ok(Some(yes.into_iter().zip(may).collect()))
    }
    /// See [`crate::Relation::cost`].
    pub fn cost(&self, known: &[bool]) -> f64 { (0..2).filter(|c| known[*c]).map(|c| self.all / self.some[c].max(1.0)).fold(self.all, f64::min) }
    /// Things are numbered below this, seen from where links start.
    pub fn things(&self) -> u32 { self.ways[0].starts.len() as u32 - 1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Links by way of hubs are the same links as those written out.
    #[test]
    fn hubs_mean_what_they_stand_for() {
        let mut x = 7u64;
        let mut roll = |n: u32| { x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); ((x >> 33) % n as u64) as u32 };
        for round in 0..3_000 {
            let (n, hubs) = (2 + roll(9), 1 + roll(3));
            let mut d = Draft { hubs, apart: round % 2 == 0, ..Default::default() };
            for _ in 0..roll(n) { d.links.push((roll(n), roll(n), roll(2) == 0)); }
            for _ in 0..roll(6) { d.into.push((roll(n), roll(hubs))); }
            for _ in 0..roll(8) { d.out.push((roll(hubs), roll(n))); }
            if roll(2) == 0 { for _ in 0..roll(4) { d.except.insert((roll(n), roll(n))); } }
            // Cycles are not asked for where something is kept back.
            let plainly = d.except.is_empty();
            let mut all = Draft { links: d.links.clone(), apart: d.apart, ..Default::default() };
            for (a, h) in &d.into { for (g, b) in &d.out { if g == h && !d.except.contains(&(*a, *b)) { all.links.push((*a, *b, false)); } } }
            let (net, all) = (d.done(), all.done());
            let some = |roll: &mut dyn FnMut(u32) -> u32| { let mut f = Found::default(); for i in 0..n { if roll(2) == 0 { f.add(i, roll(2) == 0); } } f };
            let (of, to) = (some(&mut roll), some(&mut roll));
            for back in [false, true] {
                for i in 0..n {
                    let one = |net: &Net| { let mut f = Found::default(); net.each(i, back, &mut |j, s| { f.add(j, s); }); f };
                    assert_eq!(one(&net), one(&all), "{round}");
                }
                let step = |net: &Net| { let (mut f, mut seen) = (Found::default(), Seen::default()); for (i, sure) in of.iter() { net.spread(i, back, &mut seen, &mut |j, s| { f.add(j, s && sure); }); } f };
                assert_eq!(step(&net), step(&all), "{round}");
                assert_eq!(net.linked(&of.may, back, &to), all.linked(&of.may, back, &to), "{round}");
            }
            if plainly { assert_eq!(net.cycle(&of), all.cycle(&of), "{round}"); }
            // Counted for all at once, and by a walk for each.
            let these: Vec<u32> = of.may.iter().collect();
            for back in [false, true] {
                for to in [None, Some(&to)] {
                    let slow: Vec<(usize, usize)> = these.iter().map(|i| {
                        let (mut f, mut todo) = (Found::default(), vec![(*i, true)]);
                        while let Some((i, s)) = todo.pop() { net.each(i, back, &mut |j, t| if f.add(j, s && t) { todo.push((j, s && t)); }); }
                        if let Some(to) = to { f = f.both(to); }
                        (f.yes.len(), f.may.len())
                    }).collect();
                    assert_eq!(net.reached(&these, back, to, &Progress::default()).unwrap().unwrap(), slow, "{round}");
                }
            }
        }
    }
}
