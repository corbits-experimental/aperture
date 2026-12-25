//! The graph as a handful of flat parts, each an array of records of one size.
//! Kept in files, a part is mapped: opening it reads nothing, a question
//! touches only the pages it needs, and the system drops them when memory is
//! short. Rows are ordered by file, so what belongs together lies together.
//!
//! A sheet never changes once written; [`crate::CodeGraph`] holds what was
//! edited since.

use crate::{Confidence, EdgeKind, EdgeRow, Error, FileRows, NodeId, NodeRow, Result, ViewId};
use bytemuck::{Pod, Zeroable};
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use std::ops::{Deref, Range};
use std::sync::Arc;

const VERSION: u32 = 1;
/// No node, no edge, no file.
pub(crate) const NONE: u32 = u32::MAX;

/// Bytes that stay as and where they are.
///
/// # Safety
/// `bytes` must return the same address, length and contents every time.
pub unsafe trait Held: Send + Sync {
    fn bytes(&self) -> &[u8];
}
pub type Bytes = Arc<dyn Held>;
/// A part that is written from front to back.
pub trait Append: Send {
    fn add(&mut self, bytes: &[u8]) -> Result<()>;
    fn done(self: Box<Self>) -> Result<Bytes>;
}
/// A part of a known size, filled in any order. Starts as zeros, aligned to
/// eight bytes.
pub trait Space: Send {
    fn bytes(&mut self) -> &mut [u8];
    fn done(self: Box<Self>) -> Result<Bytes>;
}
/// Where the parts of a sheet are kept.
pub trait Place {
    fn append(&self, part: &'static str) -> Result<Box<dyn Append>>;
    fn space(&self, part: &'static str, bytes: usize) -> Result<Box<dyn Space>>;
    /// A part that only the writing needed can go.
    fn drop_part(&self, part: &'static str);
    /// Bytes to spend on writing strings once that are there many times.
    fn memory(&self) -> usize { 100 << 20 }
}

/// Parts in memory.
pub struct InMemory;
#[derive(Default)]
struct Words { of: Vec<u64>, len: usize }
// SAFETY: the vector is not touched again once it is shared.
unsafe impl Held for Words { fn bytes(&self) -> &[u8] { &bytemuck::cast_slice(&self.of)[..self.len] } }
impl Append for Words {
    fn add(&mut self, b: &[u8]) -> Result<()> {
        let end = self.len + b.len();
        if end > self.of.len() * 8 { self.of.resize(end.div_ceil(8).max(self.of.len() + self.of.len() / 2), 0); }
        bytemuck::cast_slice_mut::<u64, u8>(&mut self.of)[self.len..end].copy_from_slice(b);
        self.len = end;
        Ok(())
    }
    fn done(mut self: Box<Self>) -> Result<Bytes> { self.of.truncate(self.len.div_ceil(8)); self.of.shrink_to_fit(); Ok(Arc::new(*self)) }
}
impl Space for Words {
    fn bytes(&mut self) -> &mut [u8] { &mut bytemuck::cast_slice_mut(&mut self.of)[..self.len] }
    fn done(self: Box<Self>) -> Result<Bytes> { Ok(Arc::new(*self)) }
}
impl Place for InMemory {
    fn append(&self, _: &'static str) -> Result<Box<dyn Append>> { Ok(Box::<Words>::default()) }
    fn space(&self, _: &'static str, n: usize) -> Result<Box<dyn Space>> { Ok(Box::new(Words { of: vec![0; n.div_ceil(8)], len: n })) }
    fn drop_part(&self, _: &'static str) {}
}

/// A part, read as records.
pub struct Part<T: 'static> { of: &'static [T], _keep: Bytes }
impl<T: Pod> Part<T> {
    pub fn new(b: Bytes) -> Result<Part<T>> {
        // Nothing at all may lie anywhere.
        if b.bytes().is_empty() { return Ok(Part { of: &[], _keep: b }); }
        let of: &[T] = bytemuck::try_cast_slice(b.bytes()).map_err(|e| Error::backend("graph", e))?;
        // SAFETY: `Held` promises that the bytes stay, and they are kept as
        // long as the slice, which leaves here only with our own lifetime.
        let of = unsafe { std::slice::from_raw_parts(of.as_ptr(), of.len()) };
        Ok(Part { of, _keep: b })
    }
}
// SAFETY: nothing changes a vector that is only shared.
unsafe impl Held for Vec<u32> { fn bytes(&self) -> &[u8] { bytemuck::cast_slice(self) } }
impl From<Vec<u32>> for Part<u32> { fn from(v: Vec<u32>) -> Self { Part::new(Arc::new(v)).expect("aligned") } }
impl<T> Deref for Part<T> { type Target = [T]; fn deref(&self) -> &[T] { self.of } }

/// Where a string lies among the strings: 40 bits of place, 24 of length.
#[derive(Clone, Copy, Default, Pod, Zeroable)]
#[repr(transparent)]
pub(crate) struct Str(u64);
const LONGEST: usize = (1 << 24) - 1;

/// What nearly every question asks of a node.
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub(crate) struct Hot { pub id: u64, pub name: Str, pub file: u32, pub start: u32, pub end: u32, pub line: u32, pub end_line: u32, pub sub: u16, pub lang: u16, pub kind: u8, /// 1 if exported, and 2 if public.
    pub shown: u8, _pad: [u8; 6] }
/// The rest.
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub(crate) struct Cold { pub qname: Str, pub signature: Str, pub text: Str, pub attrs: Str, pub ast_hash: u64, pub shape_hash: u64, pub name_start: u32, pub name_end: u32, pub views: u32, _pad: u32 }
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub(crate) struct Link { pub src: u32, pub dst: u32, pub file: u32, pub start: u32, pub end: u32, pub line: u32, pub detail: u32, pub kind: u8, pub view: u8, pub confidence: u8, pub best: u8 }
/// A link whose ends are not yet found.
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Loose { src: u64, dst: u64, link: Link }
/// Where the links of a node begin, and how many of them are the best ones,
/// which come first.
#[derive(Clone, Copy, Default, Pod, Zeroable)]
#[repr(C)]
struct Run { start: u32, best: u32 }
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct File { path: Str, first: u32, count: u32 }
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Id { id: u64, at: u32, _pad: u32 }
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Pod, Zeroable)]
#[repr(C)]
struct Pair { key: u32, at: u32 }

#[derive(serde::Serialize, serde::Deserialize)]
struct Head { version: u32, nodes: u32, links: u32, best: u32, words: Vec<String>, sizes: Vec<u64> }

pub struct Sheet {
    head: Head,
    strings: Part<u8>,
    pub(crate) hot: Part<Hot>,
    pub(crate) cold: Part<Cold>,
    pub(crate) links: Part<Link>,
    details: Part<Str>,
    out: Part<Run>,
    /// Positions of links, by where they lead.
    into: Part<u32>,
    inc: Part<Run>,
    files: Part<File>,
    /// Files by path.
    paths: Part<u32>,
    ids: Part<Id>,
    names: Part<Pair>,
    /// Links written in another file than the one their source is in, by file.
    foreign: Part<Pair>,
}
const LOOSE: &str = "loose";

fn hash(s: &str) -> u32 { let h = crate::stable_hash(s.as_bytes()); (h ^ (h >> 32)) as u32 }

impl Sheet {
    /// Write rows as they come, holding no more than one part of them.
    pub fn write(place: &dyn Place, files: &mut dyn Iterator<Item = Arc<Vec<FileRows>>>) -> Result<Sheet> {
        let mut w = Writer::new(place)?;
        for b in files { let _trace = tracing::info_span!("write rows").entered(); for f in &*b { w.file(&f.path, &f.nodes.iter().collect::<Vec<_>>(), &f.edges.iter().collect::<Vec<_>>())?; } }
        w.finish()
    }
    pub fn open(part: &dyn Fn(&'static str) -> Result<Bytes>) -> Result<Sheet> {
        let head: Head = postcard::from_bytes(part("head")?.bytes()).map_err(|e| Error::backend("graph", e))?;
        let s = Sheet {
            strings: Part::new(part("strings")?)?, hot: Part::new(part("hot")?)?, cold: Part::new(part("cold")?)?, links: Part::new(part("links")?)?, details: Part::new(part("details")?)?,
            out: Part::new(part("out")?)?, into: Part::new(part("into")?)?, inc: Part::new(part("inc")?)?, files: Part::new(part("files")?)?, paths: Part::new(part("paths")?)?,
            ids: Part::new(part("ids")?)?, names: Part::new(part("names")?)?, foreign: Part::new(part("foreign")?)?, head,
        };
        if s.head.version == VERSION && s.head.sizes == s.sizes() { Ok(s) } else { Err(Error::backend("graph", "written by another version, or incomplete")) }
    }
    /// Records in each part, to notice one that was cut short.
    fn sizes(&self) -> Vec<u64> {
        [self.strings.len(), self.hot.len(), self.cold.len(), self.links.len(), self.details.len(), self.out.len(), self.into.len(), self.inc.len(), self.files.len(), self.paths.len(), self.ids.len(), self.names.len(), self.foreign.len()].map(|n| n as u64).into()
    }
    pub fn len(&self) -> usize { self.head.nodes as usize }
    pub fn is_empty(&self) -> bool { self.head.nodes == 0 }
    pub(crate) fn best(&self) -> usize { self.head.best as usize }
    pub(crate) fn str(&self, s: Str) -> &str {
        let (at, len) = ((s.0 >> 24) as usize, s.0 as usize & LONGEST);
        // Checked, for files may be damaged.
        self.strings.get(at..at + len).and_then(|b| std::str::from_utf8(b).ok()).unwrap_or_default()
    }
    pub(crate) fn word(&self, w: u16) -> &str { self.head.words.get(w as usize).map_or("", |w| w) }
    pub(crate) fn path(&self, file: u32) -> &str { self.files.get(file as usize).map_or("", |f| self.str(f.path)) }
    pub(crate) fn detail(&self, l: &Link) -> &str { if l.detail == NONE { "" } else { self.details.get(l.detail as usize).map_or("", |s| self.str(*s)) } }
    pub(crate) fn file(&self, path: &str) -> Option<u32> { self.paths.binary_search_by(|f| self.path(*f).cmp(path)).ok().map(|i| self.paths[i]) }
    /// Files in the order of their paths.
    pub(crate) fn paths(&self) -> impl Iterator<Item = &str> + '_ { self.paths.iter().map(|f| self.path(*f)) }
    /// The nodes of a file, in the order they are written.
    pub(crate) fn within(&self, file: u32) -> Range<u32> { self.files.get(file as usize).map_or(0..0, |f| f.first..f.first + f.count) }
    pub(crate) fn find(&self, id: NodeId) -> Option<u32> {
        // Ids are spread evenly, so a guess lands close.
        let (n, mut step) = (self.ids.len(), 32);
        if n == 0 { return None; }
        let guess = ((id.0 as u128 * n as u128) >> 64) as usize;
        let (mut lo, mut hi) = (guess, guess + 1);
        while lo > 0 && self.ids[lo].id >= id.0 { lo = lo.saturating_sub(step); step *= 2; }
        step = 32;
        while hi < n && self.ids[hi - 1].id < id.0 { hi = (hi + step).min(n); step *= 2; }
        let i = lo + self.ids[lo..hi].partition_point(|x| x.id < id.0);
        self.ids.get(i).filter(|x| x.id == id.0).map(|x| x.at)
    }
    pub(crate) fn named(&self, name: &str) -> impl Iterator<Item = u32> + '_ {
        let h = hash(name);
        let name = name.to_string();
        self.names[self.names.partition_point(|p| p.key < h)..].iter().take_while(move |p| p.key == h).map(|p| p.at).filter(move |i| self.str(self.hot[*i as usize].name) == name)
    }
    fn run(runs: &[Run], i: usize, best: bool) -> Range<usize> {
        let Some([a, b]) = runs.get(i..i + 2) else { return 0..0 };
        a.start as usize..(if best { a.start + a.best } else { b.start }) as usize
    }
    #[inline]
    pub(crate) fn from(&self, i: usize, best: bool) -> &[Link] { &self.links[Self::run(&self.out, i, best)] }
    #[inline]
    pub(crate) fn onto(&self, i: usize, best: bool) -> &[u32] { &self.into[Self::run(&self.inc, i, best)] }
    /// Every link written in a file.
    pub(crate) fn links_of(&self, file: u32) -> impl Iterator<Item = &Link> + '_ {
        let w = self.within(file);
        let own = if w.is_empty() { 0..0 } else { self.out[w.start as usize].start as usize..self.out[w.end as usize].start as usize };
        let a = self.foreign.partition_point(|p| p.key < file);
        self.links[own].iter().filter(move |l| l.file == file).chain(self.foreign[a..].iter().take_while(move |p| p.key == file).map(|p| &self.links[p.at as usize]))
    }
}

/// Writes a sheet, file by file. What it holds meanwhile does not grow with
/// the number of links; the parts themselves do, and may lie on disk.
pub struct Writer<'p> {
    place: &'p dyn Place,
    strings: Box<dyn Append>, hot: Box<dyn Append>, cold: Box<dyn Append>, loose: Box<dyn Append>, details: Box<dyn Append>,
    ended: u64,
    seen: FxHashMap<Box<str>, Str>, remembered: usize, memory: usize,
    words: Vec<String>, word: FxHashMap<String, u16>,
    files: Vec<File>, file: FxHashMap<Box<str>, u32>,
    nodes: usize, links: usize, detailed: u32,
}
impl<'p> Writer<'p> {
    pub fn new(place: &'p dyn Place) -> Result<Self> {
        let a = |p| place.append(p);
        Ok(Writer { place, strings: a("strings")?, hot: a("hot")?, cold: a("cold")?, loose: a(LOOSE)?, details: a("details")?, ended: 0, seen: Default::default(), remembered: 0, memory: place.memory(), words: vec![], word: Default::default(),
            files: vec![], file: Default::default(), nodes: 0, links: 0, detailed: 0 })
    }
    fn str(&mut self, s: &str) -> Result<Str> {
        if s.is_empty() { return Ok(Str(0)); }
        if let Some(x) = self.seen.get(s) { return Ok(*x); }
        let mut end = s.len().min(LONGEST);
        while !s.is_char_boundary(end) { end -= 1; }
        if self.ended >> 40 != 0 { return Err(Error::backend("graph", "more than a terabyte of text")); }
        let x = Str(self.ended << 24 | end as u64);
        self.strings.add(&s.as_bytes()[..end])?;
        self.ended += end as u64;
        // Then it begins anew, and some are written again.
        if self.remembered >= self.memory { self.seen = Default::default(); self.remembered = 0; }
        // Long ones rarely repeat and would fill the memory.
        if s.len() <= 512 { self.remembered += 64 + s.len(); self.seen.insert(s.into(), x); }
        Ok(x)
    }
    fn one_word(&mut self, s: &str) -> Result<u16> {
        if let Some(i) = self.word.get(s) { return Ok(*i); }
        let i = u16::try_from(self.words.len()).map_err(|_| Error::backend("graph", "too many kinds of symbols"))?;
        self.words.push(s.into());
        self.word.insert(s.into(), i);
        Ok(i)
    }
    fn file_at(&mut self, path: &str) -> Result<u32> {
        if let Some(i) = self.file.get(path) { return Ok(*i); }
        let path_at = self.str(path)?;
        let i = self.files.len() as u32;
        self.files.push(File { path: path_at, first: 0, count: 0 });
        self.file.insert(path.into(), i);
        Ok(i)
    }
    /// The nodes of one file, all of them, and links written in it. Call once
    /// for a file that has nodes.
    pub fn file(&mut self, path: &str, nodes: &[&NodeRow], links: &[&EdgeRow]) -> Result<()> {
        let f = self.file_at(path)?;
        if !nodes.is_empty() {
            self.files[f as usize] = File { first: self.nodes as u32, count: nodes.len() as u32, ..self.files[f as usize] };
            let mut order: Vec<&NodeRow> = nodes.to_vec();
            order.sort_unstable_by_key(|n| (n.start, n.end, n.id));
            for n in order {
                let hot = Hot { id: n.id.0, name: self.str(&n.name)?, file: f, start: n.start, end: n.end, line: n.line, end_line: n.end_line, sub: self.one_word(&n.sub)?, lang: self.one_word(&n.lang)?, kind: n.kind as u8, shown: n.exported as u8 | (n.public as u8) << 1, _pad: [0; 6] };
                let cold = Cold { qname: self.str(&n.qname)?, signature: self.str(&n.signature)?, text: self.str(&n.text)?, attrs: self.str(&n.attrs)?, ast_hash: n.ast_hash, shape_hash: n.shape_hash, name_start: n.name_start, name_end: n.name_end, views: n.views, _pad: 0 };
                self.hot.add(bytemuck::bytes_of(&hot))?;
                self.cold.add(bytemuck::bytes_of(&cold))?;
            }
            self.nodes += nodes.len();
        }
        for e in links {
            let file = if *e.path == *path { f } else { self.file_at(&e.path)? };
            let detail = if e.detail.is_empty() { NONE } else {
                let s = self.str(&e.detail)?;
                self.details.add(bytemuck::bytes_of(&s))?;
                self.detailed += 1;
                self.detailed - 1
            };
            let link = Link { src: NONE, dst: NONE, file, start: e.start, end: e.end, line: e.line, detail, kind: e.kind as u8, view: e.view as u8, confidence: e.confidence as u8, best: e.best as u8 };
            self.loose.add(bytemuck::bytes_of(&Loose { src: e.src.0, dst: e.dst.0, link }))?;
        }
        self.links += links.len();
        if self.nodes >= NONE as usize || self.links >= NONE as usize { return Err(Error::backend("graph", "more than four billion rows")); }
        Ok(())
    }
    /// Find both ends of every link, and lay them out by where they start and
    /// by where they lead. Links without an end are left out.
    pub fn finish(self) -> Result<Sheet> {
        let _trace = tracing::info_span!("lay out links").entered();
        let Writer { place, strings, hot, cold, loose, details, words, files, nodes: n, .. } = self;
        drop((self.seen, self.word, self.file));
        let (strings, details) = (strings.done()?, details.done()?);
        let (hot, cold) = (Part::<Hot>::new(hot.done()?)?, cold.done()?);

        let mut ids = place.space("ids", n * size_of::<Id>())?;
        {
            let ids: &mut [Id] = bytemuck::cast_slice_mut(ids.bytes());
            ids.par_iter_mut().zip(hot.par_iter()).enumerate().for_each(|(i, (x, h))| *x = Id { id: h.id, at: i as u32, _pad: 0 });
            ids.par_sort_unstable_by_key(|x| (x.id, x.at));
        }
        let ids = ids.done()?;
        let named = hot.par_iter().filter(|h| h.name.0 != 0).count();
        let mut names = place.space("names", named * size_of::<Pair>())?;
        {
            let text = strings.bytes();
            let names: &mut [Pair] = bytemuck::cast_slice_mut(names.bytes());
            for (x, (i, h)) in names.iter_mut().zip(hot.iter().enumerate().filter(|(_, h)| h.name.0 != 0)) {
                let (at, len) = ((h.name.0 >> 24) as usize, h.name.0 as usize & LONGEST);
                *x = Pair { key: hash(std::str::from_utf8(&text[at..at + len]).unwrap_or_default()), at: i as u32 };
            }
            names.par_sort_unstable();
        }
        let names = names.done()?;
        let mut paths = place.space("paths", files.len() * 4)?;
        {
            let text = strings.bytes();
            let of = |f: u32| { let s = files[f as usize].path.0; let at = (s >> 24) as usize; &text[at..at + (s as usize & LONGEST)] };
            let paths: &mut [u32] = bytemuck::cast_slice_mut(paths.bytes());
            paths.iter_mut().enumerate().for_each(|(i, p)| *p = i as u32);
            paths.par_sort_unstable_by(|a, b| of(*a).cmp(of(*b)));
        }
        let paths = paths.done()?;
        let mut kept = place.append("files")?;
        kept.add(bytemuck::cast_slice(&files))?;
        let kept = kept.done()?;

        // A sheet with no links yet can already find nodes.
        let none = || -> Result<Bytes> { Ok(Arc::new(Words::default())) };
        let blank = Sheet {
            head: Head { version: VERSION, nodes: n as u32, links: 0, best: 0, words, sizes: vec![] }, strings: Part::new(strings)?, hot, cold: Part::new(cold)?, links: Part::new(none()?)?, details: Part::new(details)?, out: Part::new(none()?)?,
            into: Part::new(none()?)?, inc: Part::new(none()?)?, files: Part::new(kept)?, paths: Part::new(paths)?, ids: Part::new(ids)?, names: Part::new(names)?, foreign: Part::new(none()?)?,
        };
        let loose = Part::<Loose>::new(loose.done()?)?;
        const MANY: usize = 1 << 20;
        // Both ends of a part of the links; the count of links by end.
        let ends = |part: &[Loose]| -> Vec<(u32, u32)> {
            part.par_iter().map(|l| match (blank.find(NodeId(l.src)), blank.find(NodeId(l.dst))) { (Some(a), Some(b)) => (a, b), _ => (NONE, NONE) }).collect()
        };
        let (mut out, mut inc) = (place.space("out", (n + 1) * size_of::<Run>())?, place.space("inc", (n + 1) * size_of::<Run>())?);
        let (mut m, mut best) = (0usize, 0usize);
        let mut far: Vec<Pair> = vec![];
        let mut ended = place.space("ends", loose.len() * size_of::<Pair>())?;
        {
            let (out, inc): (&mut [Run], &mut [Run]) = (bytemuck::cast_slice_mut(out.bytes()), bytemuck::cast_slice_mut(inc.bytes()));
            let ended: &mut [Pair] = bytemuck::cast_slice_mut(ended.bytes());
            for (part, to) in loose.chunks(MANY).zip(ended.chunks_mut(MANY)) {
                for ((l, (a, b)), to) in part.iter().zip(ends(part)).zip(to) {
                    *to = Pair { key: a, at: b };
                    if a == NONE { continue; }
                    m += 1;
                    best += l.link.best as usize;
                    // `start` counts for now.
                    for r in [&mut out[a as usize], &mut inc[b as usize]] { r.start += 1; r.best += l.link.best as u32; }
                }
            }
            for runs in [out, inc] {
                let mut at = 0;
                for r in runs { let count = r.start; r.start = at; at += count; }
            }
        }
        let ended = Part::<Pair>::new(ended.done()?)?;
        let mut links = place.space("links", m * size_of::<Link>())?;
        {
            let links: &mut [Link] = bytemuck::cast_slice_mut(links.bytes());
            let runs: &[Run] = bytemuck::cast_slice(out.bytes());
            let mut next: Vec<u32> = runs[..n].iter().map(|r| r.start).collect();
            for (l, e) in loose.iter().zip(ended.iter()).filter(|(_, e)| e.key != NONE) {
                links[next[e.key as usize] as usize] = Link { src: e.key, dst: e.at, ..l.link };
                next[e.key as usize] += 1;
            }
            // In one order, however they came.
            let mut parts: Vec<&mut [Link]> = vec![];
            let (mut rest, mut from, mut begun) = (links, 0usize, 0u32);
            for i in 1..=n {
                if runs[i].start - begun < 1 << 16 && i < n { continue; }
                let (a, b) = std::mem::take(&mut rest).split_at_mut((runs[i].start - begun) as usize);
                (rest, begun) = (b, runs[i].start);
                parts.push(a);
                from = i;
            }
            debug_assert!(n == 0 || from == n);
            parts.into_par_iter().for_each(|p| p.sort_unstable_by_key(|l| (l.src, std::cmp::Reverse(l.best), l.dst, l.kind, l.file, l.start, l.end, l.view, l.confidence)));
        }
        drop((loose, ended));
        place.drop_part(LOOSE);
        place.drop_part("ends");
        let links = Part::<Link>::new(links.done()?)?;
        let mut into = place.space("into", m * 4)?;
        {
            let into: &mut [u32] = bytemuck::cast_slice_mut(into.bytes());
            let runs: &[Run] = bytemuck::cast_slice(inc.bytes());
            let mut next: Vec<Run> = runs[..n].iter().map(|r| Run { start: r.start + r.best, best: r.start }).collect();
            for (i, l) in links.iter().enumerate() {
                let to = &mut next[l.dst as usize];
                let to = if l.best != 0 { &mut to.best } else { &mut to.start };
                into[*to as usize] = i as u32;
                *to += 1;
                if blank.hot[l.src as usize].file != l.file { far.push(Pair { key: l.file, at: i as u32 }); }
            }
        }
        far.sort_unstable();
        let mut foreign = place.append("foreign")?;
        foreign.add(bytemuck::cast_slice(&far))?;
        // Last, so that a sheet without it was never finished.
        let mut s = Sheet { links, out: Part::new(out.done()?)?, inc: Part::new(inc.done()?)?, into: Part::new(into.done()?)?, foreign: Part::new(foreign.done()?)?, ..blank };
        s.head = Head { links: m as u32, best: best as u32, sizes: s.sizes(), ..s.head };
        let mut h = place.append("head")?;
        h.add(&postcard::to_allocvec(&s.head).map_err(|e| Error::backend("graph", e))?)?;
        h.done()?;
        Ok(s)
    }
}
impl Link {
    pub(crate) fn kind(&self) -> EdgeKind { EdgeKind::from_code(self.kind).unwrap_or(EdgeKind::References) }
    pub(crate) fn view(&self) -> ViewId { ViewId::from_code(self.view) }
    pub(crate) fn confidence(&self) -> Confidence { Confidence::from_code(self.confidence) }
}
