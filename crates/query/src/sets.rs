//! Sets of things, and answers made of what is certain and what is possible.

/// A set of things. One with few in it is a list in order, for there may be
/// millions of such sets; one with many has a bit for each number there is,
/// and how many are set, which is asked for every row.
#[derive(Clone, Debug)]
pub enum Bits { Few(Vec<u32>), Many(Vec<u64>, usize) }
/// The most that a list holds.
const FEW: usize = 256;
thread_local! { /// Memory of wide sets that are gone, for the next ones: a question
    /// may make one for each function, only to count what is in it.
    static SPARE: std::cell::RefCell<Vec<Vec<u64>>> = const { std::cell::RefCell::new(vec![]) }; }
/// How many of them wait, and the most words that one may have.
const SPARES: usize = 4;
const WIDEST: usize = 1 << 17;
fn spare() -> Vec<u64> { SPARE.try_with(|s| s.borrow_mut().pop()).ok().flatten().unwrap_or_default() }
impl Drop for Bits {
    fn drop(&mut self) {
        let Bits::Many(v, _) = self else { return };
        if v.capacity() > WIDEST { return; }
        let mut v = std::mem::take(v);
        v.clear();
        let _ = SPARE.try_with(|s| { let mut s = s.borrow_mut(); if s.len() < SPARES { s.push(v); } });
    }
}
impl Default for Bits { fn default() -> Self { Bits::Few(vec![]) } }
impl PartialEq for Bits { fn eq(&self, o: &Bits) -> bool { self.iter().eq(o.iter()) } }
impl Bits {
    fn many(v: Vec<u64>) -> Bits { let n = v.iter().map(|w| w.count_ones() as usize).sum(); Bits::Many(v, n) }
    /// Of these words. Most results for a single thing are small; they never
    /// take the memory of a wide set.
    fn of(words: impl Iterator<Item = u64> + Clone) -> Bits {
        let n: usize = words.clone().map(|w| w.count_ones() as usize).sum();
        if n > FEW { let mut v = spare(); v.extend(words); return Bits::Many(v, n); }
        let mut v = Vec::with_capacity(n);
        for (i, mut w) in words.enumerate() { while w != 0 { v.push(i as u32 * 64 + w.trailing_zeros()); w &= w - 1; } }
        Bits::Few(v)
    }
    #[inline]
    pub fn has(&self, i: u32) -> bool { match self { Bits::Few(v) => v.binary_search(&i).is_ok(), Bits::Many(v, _) => v.get(i as usize / 64).is_some_and(|w| w >> (i % 64) & 1 == 1) } }
    /// Was it new?
    pub fn add(&mut self, i: u32) -> bool {
        if let Bits::Few(v) = self {
            let at = if v.last().is_none_or(|l| *l < i) { v.len() } else { match v.binary_search(&i) { Ok(_) => return false, Err(at) => at } };
            if v.len() < FEW { v.insert(at, i); return true; }
            let mut all = spare();
            all.resize(v[FEW - 1].max(i) as usize / 64 + 1, 0);
            for i in v.iter() { all[*i as usize / 64] |= 1 << (i % 64); }
            *self = Bits::Many(all, FEW);
        }
        let Bits::Many(v, n) = self else { unreachable!("made just now") };
        let (w, bit) = (i as usize / 64, 1u64 << (i % 64));
        if w >= v.len() { v.resize(w + 1, 0); }
        let new = v[w] & bit == 0;
        v[w] |= bit;
        *n += new as usize;
        new
    }
    pub fn len(&self) -> usize { match self { Bits::Few(v) => v.len(), Bits::Many(_, n) => *n } }
    pub fn is_empty(&self) -> bool { self.len() == 0 }
    /// How much memory it takes.
    pub fn bytes(&self) -> usize { match self { Bits::Few(v) => v.capacity() * 4, Bits::Many(v, _) => v.capacity() * 8 } }
    pub fn iter(&self) -> impl Iterator<Item = u32> + '_ {
        let (few, many): (&[u32], &[u64]) = match self { Bits::Few(v) => (v, &[]), Bits::Many(v, _) => (&[], v) };
        few.iter().copied().chain(many.iter().enumerate().flat_map(|(i, w)| { let mut w = *w; std::iter::from_fn(move || { if w == 0 { return None; } let b = w.trailing_zeros(); w &= w - 1; Some(i as u32 * 64 + b) }) }))
    }
    fn only(&self, keep: impl Fn(u32) -> bool) -> Bits { self.iter().filter(|i| keep(*i)).collect() }
    pub fn and(&self, o: &Bits) -> Bits {
        match (self, o) {
            (Bits::Many(a, _), Bits::Many(b, _)) => Bits::of(a.iter().zip(b).map(|(a, b)| a & b)),
            (Bits::Few(_), _) => self.only(|i| o.has(i)),
            _ => o.only(|i| self.has(i)),
        }
    }
    pub fn or(&self, o: &Bits) -> Bits {
        match (self, o) {
            (Bits::Many(a, _), Bits::Many(b, _)) => { let (a, b) = if a.len() < b.len() { (b, a) } else { (a, b) }; let mut v = a.clone(); for (x, y) in v.iter_mut().zip(b) { *x |= y; } Bits::many(v) }
            _ => { let (few, many) = if matches!(self, Bits::Few(_)) { (self, o) } else { (o, self) }; let mut v = many.clone(); for i in few.iter() { v.add(i); } v }
        }
    }
    pub fn minus(&self, o: &Bits) -> Bits {
        match (self, o) {
            (Bits::Few(_), _) => self.only(|i| !o.has(i)),
            (Bits::Many(a, _), Bits::Many(b, _)) => Bits::of(a.iter().zip(b.iter().copied().chain(std::iter::repeat(0))).map(|(a, b)| a & !b)),
            (Bits::Many(a, _), Bits::Few(b)) => { let mut v = a.clone(); for i in b { if let Some(w) = v.get_mut(*i as usize / 64) { *w &= !(1 << (i % 64)); } } Bits::many(v) }
        }
    }
}
impl FromIterator<u32> for Bits { fn from_iter<T: IntoIterator<Item = u32>>(t: T) -> Bits { let mut b = Bits::default(); for i in t { b.add(i); } b } }

/// An answer: what certainly belongs to it, and what possibly does. `may`
/// holds everything in `yes`; the difference is what is unknown.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Found { pub yes: Bits, pub may: Bits, /// A search for it stopped early: there may be more.
    pub more: bool, /// As what a condition holds for: those for which such a search was
    /// asked, so that it is not certain that it does not hold.
    pub open: Bits }
impl Found {
    /// Did this change anything?
    pub fn add(&mut self, i: u32, sure: bool) -> bool { let new = self.may.add(i); sure && self.yes.add(i) || new }
    pub fn both(&self, o: &Found) -> Found { Found { yes: self.yes.and(&o.yes), may: self.may.and(&o.may), ..self.join(o) } }
    pub fn either(&self, o: &Found) -> Found { Found { yes: self.yes.or(&o.yes), may: self.may.or(&o.may), ..self.join(o) } }
    /// Certainly gone from the result is only what `o` certainly holds, and
    /// certainly left is only what `o` cannot hold.
    pub fn except(&self, o: &Found) -> Found { Found { yes: if o.more { Bits::default() } else { self.yes.minus(&o.may) }, may: self.may.minus(&o.yes), more: self.more, open: Bits::default() } }
    /// Of `these`, those for which a condition does not hold.
    pub fn not(&self, these: &Bits) -> Found { Found { yes: these.minus(&self.may).minus(&self.open), may: these.minus(&self.yes), more: false, open: self.open.clone() } }
    /// What two of them leave open.
    fn join(&self, o: &Found) -> Found { Found { more: self.more || o.more, open: if o.open.is_empty() { self.open.clone() } else { self.open.or(&o.open) }, ..Default::default() } }
    pub fn bytes(&self) -> usize { self.yes.bytes() + self.may.bytes() + self.open.bytes() }
    pub fn iter(&self) -> impl Iterator<Item = (u32, bool)> + '_ { self.may.iter().map(|i| (i, self.yes.has(i))) }
}
