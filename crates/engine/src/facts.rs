//! Facts in the cache. All that is known of a file is several times larger
//! than what linking needs of *all* files at once: the [`Outline`]. Outlines
//! stay at hand; the facts are read again when the file's rows are made.

use crate::Engine;
use aperture_model::{sheet::Part, *};
use aperture_module_api::Bodies;
use aperture_store_api::*;
use bytemuck::{Pod, Zeroable, cast_slice};
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::ops::Range;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, sync_channel};

/// What other files may ask of this one. It is read where it lies, many
/// outlines in one piece of memory, which may be that of a file: the system
/// then takes back what is not used. First the [`Head`], then for each count
/// in it so many records, then the text.
pub(crate) struct Outline { of: Arc<Part<u32>>, at: Range<usize>, head: Head }
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Head {
    bytes: u32,
    /// About how many rows the file has.
    rows: u32,
    defs: u32, holds: u32, bases: u32, imports: u32, names: u32, says: u32, text: u32,
}
/// A place in the text; at `NONE` if there is none. Every name is there once.
#[derive(Clone, Copy, PartialEq, Eq, Pod, Zeroable)]
#[repr(C)]
struct Text { at: u32, len: u32 }
const NO_TEXT: Text = Text { at: NONE, len: 0 };
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Line { name: Text, signature: Text, owner: Text, name_start: u32, name_end: u32, parent: u32, params_hash: u32, kind: u32 }
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct HoldLine { of: u32, name: Text, holds: Text }
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct BaseLine { of: u32, name: Text, qualifier: Text }
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct ImportLine { specifier: Text, start: u32, end: u32, in_def: u32, names: u32, count: u32, mechanism: u16, exported: u16 }
/// How many numbers a record is.
const fn wide<T>() -> usize { size_of::<T>() / 4 }

/// Is this `impl<T: Clone> Show for T`, so that anything has it?
pub(crate) fn blanket(signature: &str, name: &str) -> bool {
    signature.strip_prefix("impl<").and_then(|s| s.split_once('>')).is_some_and(|s| s.0.split(',').any(|p| p.split(':').next().unwrap_or("").trim() == name))
}
/// `<K, V>` of a type or a function, and what follows; in Python also
/// `[T]` of `class Box(Generic[T])`.
pub(crate) fn made_for<'a>(signature: &'a str, name: &str) -> Option<&'a str> {
    let s = &signature[signature.find(name).filter(|_| !name.is_empty())? + name.len()..];
    if s.starts_with(['<', '[']) { return Some(s); }
    if !s.starts_with('(') || !signature.starts_with("class ") { return None; }
    ["Generic[", "Protocol["].iter().find_map(|w| s.find(w).map(|i| &s[i + w.len() - 1..]))
}
/// A definition, as [`DefFact`] has it. Of the signatures only those are here
/// that tell linking something: what a type is made for, as in `Store<T>`, and
/// default exports.
#[derive(Clone, Copy)]
pub(crate) struct Def<'a> { pub name: &'a str, pub signature: &'a str, pub owner: Option<&'a str>, pub name_span: Span, pub parent: Option<u32>, pub params_hash: u32, pub kind: SymbolKind, /// Not for those who take all there is, as `use x::*` does.
    pub hidden: bool }
/// See [`HoldFact`].
#[derive(Clone, Copy)]
pub(crate) struct Hold<'a> { pub of: u32, pub name: &'a str, pub holds: &'a str }
/// A reference to something that a definition extends or implements.
#[derive(Clone, Copy)]
pub(crate) struct Base<'a> { pub of: u32, pub name: &'a str, pub qualifier: Option<&'a str> }
/// See [`ImportFact`].
#[derive(Clone, Copy)]
pub(crate) struct Import<'a> { x: &'a Outline, line: &'a ImportLine }
#[derive(Clone, Copy)]
pub(crate) struct Name<'a> { x: &'a Outline, line: &'a [Text; 2] }
impl<'a> Import<'a> {
    pub fn specifier(self) -> &'a str { self.x.text(self.line.specifier) }
    pub fn mechanism(self) -> ImportMechanism { ImportMechanism::from_code(self.line.mechanism as u8) }
    pub fn exported(self) -> bool { self.line.exported & 1 != 0 }
    /// See [`ImportFact::hidden`].
    pub fn hidden(self) -> bool { self.line.exported & 4 != 0 }
    pub fn in_def(self) -> Option<u32> { (self.line.in_def != NONE).then_some(self.line.in_def) }
    pub fn names(self) -> impl Iterator<Item = Name<'a>> {
        let (from, n) = (self.line.names as usize, self.line.count as usize);
        self.x.names().get(from..from + n).unwrap_or_default().iter().map(move |line| Name { x: self.x, line })
    }
    pub fn fact(self) -> ImportFact {
        let names = self.names().map(|n| ImportedName { name: n.name().into(), alias: n.alias().into() }).collect();
        ImportFact { specifier: self.specifier().into(), mechanism: self.mechanism(), names, span: Span { start: self.line.start, end: self.line.end }, in_def: self.in_def(), exported: self.exported(), public: self.line.exported & 2 != 0, hidden: self.hidden() }
    }
}
impl<'a> Name<'a> {
    pub fn name(self) -> &'a str { self.x.text(self.line[0]) }
    pub fn alias(self) -> &'a str { self.x.text(self.line[1]) }
    /// Whether it is known here by this name.
    pub fn is_known_as(self, alias: &str) -> bool { self.line[1].len as usize == alias.len() && self.x.bytes_of(self.line[1]) == alias.as_bytes() }
    /// `export * from`, `use x::*`.
    pub fn is_all(self) -> bool { self.line[1].len == 0 && self.name() == "*" }
}

/// How a name is known in [`Outline::says_any`].
pub(crate) fn said(name: &str) -> u32 { stable_hash(name.as_bytes()) as u32 }
/// The names in an expression or a type of `HoldFact`.
pub(crate) fn words(e: &str) -> impl Iterator<Item = &str> { e.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$')).map(|w| w.trim_start_matches('$')).filter(|w| !w.is_empty()) }

impl Outline {
    pub fn of(f: &FileFacts) -> Outline {
        let of = Part::from(Outline::write(f));
        Outline::read(&Arc::new(of), 0).expect("just written")
    }
    fn write(f: &FileFacts) -> Vec<u32> {
        let (mut text, mut known) = (String::new(), FxHashMap::<&str, Text>::default());
        let mut put = |s| *known.entry(s).or_insert_with(|| { let at = text.len() as u32; text.push_str(s); Text { at, len: s.len() as u32 } });
        let telling = |d: &DefFact| d.kind == SymbolKind::Impl && blanket(&d.signature, &d.name) || d.signature.starts_with("export default") || made_for(&d.signature, &d.name).is_some();
        // What `__all__` leaves out is not for those who take all there is.
        let listed = |n: &str| f.offers.as_ref().map(|all| all.iter().any(|a| a == n));
        let offered = |d: &DefFact| if d.parent.is_none() { listed(&d.name).unwrap_or(d.exported) } else { d.exported };
        let defs: Vec<Line> = f.defs.iter().map(|d| Line {
            name: put(&d.name), signature: put(if telling(d) { &d.signature } else { "" }), owner: d.owner.as_deref().map_or(NO_TEXT, &mut put),
            name_start: d.name_span.start, name_end: d.name_span.end, parent: d.parent.unwrap_or(NONE), params_hash: d.params_hash, kind: d.kind as u32 | (!offered(d) as u32) << 16,
        }).collect();
        let mut by_name: Vec<u32> = (0..f.defs.len() as u32).collect();
        by_name.sort_by(|a, b| f.defs[*a as usize].name.cmp(&f.defs[*b as usize].name).then(a.cmp(b)));
        let holds: Vec<HoldLine> = f.holds.iter().map(|h| HoldLine { of: h.of, name: put(&h.name), holds: put(&h.holds) }).collect();
        let bases: Vec<BaseLine> = f.refs.iter().filter(|r| r.in_def != NONE && matches!(r.kind, RefKind::Extends | RefKind::Implements))
            .map(|r| BaseLine { of: r.in_def, name: put(f.name(r.name)), qualifier: if r.qualifier == NONE { NO_TEXT } else { put(f.name(r.qualifier)) } }).collect();
        let mut names: Vec<[Text; 2]> = vec![];
        let imports: Vec<ImportLine> = f.imports.iter().map(|i| {
            let at = names.len() as u32;
            names.extend(i.names.iter().map(|n| [put(&n.name), put(&n.alias)]));
            ImportLine { specifier: put(&i.specifier), start: i.span.start, end: i.span.end, in_def: i.in_def.unwrap_or(NONE), names: at, count: i.names.len() as u32, mechanism: i.mechanism as u16, exported: i.exported as u16 | (i.public as u16) << 1 | ((i.hidden || i.names.iter().all(|n| listed(&n.alias) == Some(false)) && i.names.iter().all(|n| !n.alias.is_empty()) && !i.names.is_empty()) as u16) << 2 }
        }).collect();
        let mut says: Vec<u32> = f.names.iter().flat_map(|n| std::iter::once(said(n)).chain(words(n).filter(|w| w.len() < n.len()).map(said))).collect();
        says.sort_unstable();
        says.dedup();
        let n = |n: usize| n as u32;
        let head = Head { bytes: f.bytes, rows: n(1 + f.refs.len() + f.defs.len()), defs: n(defs.len()), holds: n(holds.len()), bases: n(bases.len()), imports: n(imports.len()), names: n(names.len()), says: n(says.len()), text: n(text.len()) };
        let mut text = text.into_bytes();
        text.resize(text.len().next_multiple_of(4), 0);
        // The text may lie anywhere, so it is not cast but put together.
        let text: Vec<u32> = text.chunks_exact(4).map(|b| u32::from_ne_bytes(b.try_into().expect("four bytes"))).collect();
        [cast_slice(&[head]), cast_slice(&defs), &by_name, cast_slice(&holds), cast_slice(&bases), cast_slice(&imports), cast_slice(&names), &says, &text].concat()
    }
    /// The outline that begins there; none if it is damaged.
    fn read(of: &Arc<Part<u32>>, at: usize) -> Option<Outline> {
        let head: Head = *bytemuck::from_bytes(cast_slice(of.get(at..at + wide::<Head>())?));
        let end = at + Outline::text_at(&head) + (head.text as usize).div_ceil(4);
        (end <= of.len()).then(|| Outline { of: of.clone(), at: at..end, head }).filter(Outline::is_sound)
    }
    /// Whether everything in it that refers to a definition refers to one that
    /// is there, and no definition is around itself: who follows the parents
    /// of a damaged outline would never arrive.
    fn is_sound(&self) -> bool {
        let n = self.head.defs;
        let lines = self.lines();
        // Most parents come before what is in them; only others can form a circle.
        let arrives = |i: usize| {
            let (mut at, mut steps) = (lines[i].parent, 0);
            while at != NONE && steps <= n { let Some(l) = lines.get(at as usize) else { return false }; (at, steps) = (l.parent, steps + 1); }
            at == NONE
        };
        lines.iter().enumerate().all(|(i, l)| l.parent == NONE || (l.parent as usize) < i || arrives(i))
            && self.some::<u32>(wide::<Head>() + self.len() * wide::<Line>(), n).iter().all(|i| *i < n)
            && self.hold_lines().iter().all(|h| h.of < n || h.of == NONE)
            && self.import_lines().iter().all(|i| i.in_def < n || i.in_def == NONE)
    }
    fn after_defs(h: &Head) -> usize { wide::<Head>() + h.defs as usize * (wide::<Line>() + 1) }
    fn after_bases(h: &Head) -> usize { Outline::after_defs(h) + h.holds as usize * wide::<HoldLine>() + h.bases as usize * wide::<BaseLine>() }
    fn says_at(h: &Head) -> usize { Outline::after_bases(h) + h.imports as usize * wide::<ImportLine>() + h.names as usize * wide::<[Text; 2]>() }
    fn text_at(h: &Head) -> usize { Outline::says_at(h) + h.says as usize }
    /// So many records from there on.
    fn some<T: Pod>(&self, from: usize, n: u32) -> &[T] { let from = self.at.start + from; cast_slice(&self.of[from..from + n as usize * wide::<T>()]) }

    fn bytes_of(&self, t: Text) -> &[u8] {
        let text: &[u8] = cast_slice(&self.of[self.at.start + Outline::text_at(&self.head)..self.at.end]);
        // Checked, for files may be damaged.
        text.get(t.at as usize..t.at as usize + t.len as usize).unwrap_or_default()
    }
    fn text(&self, t: Text) -> &str { std::str::from_utf8(self.bytes_of(t)).unwrap_or_default() }
    fn maybe(&self, t: Text) -> Option<&str> { (t != NO_TEXT).then(|| self.text(t)) }

    pub fn bytes(&self) -> u32 { self.head.bytes }
    pub fn rows(&self) -> usize { self.head.rows as usize }
    pub fn len(&self) -> usize { self.head.defs as usize }
    fn lines(&self) -> &[Line] { self.some(wide::<Head>(), self.head.defs) }
    fn def_of(&self, d: &Line) -> Def<'_> {
        Def { name: self.text(d.name), signature: self.text(d.signature), owner: self.maybe(d.owner), name_span: Span { start: d.name_start, end: d.name_end }, parent: (d.parent != NONE).then_some(d.parent), params_hash: d.params_hash, kind: SymbolKind::from_code(d.kind as u8), hidden: d.kind >> 16 & 1 != 0 }
    }
    pub fn def(&self, i: u32) -> Def<'_> { self.def_of(&self.lines()[i as usize]) }
    pub fn defs(&self) -> impl Iterator<Item = (u32, Def<'_>)> { self.lines().iter().enumerate().map(|(i, d)| (i as u32, self.def_of(d))) }
    /// Definitions of this name.
    pub fn named(&self, n: &str) -> std::iter::Copied<std::slice::Iter<'_, u32>> {
        let (lines, by_name) = (self.lines(), self.some::<u32>(wide::<Head>() + self.len() * wide::<Line>(), self.head.defs));
        let name = |i: &u32| self.bytes_of(lines[*i as usize].name);
        let from = by_name.partition_point(|i| name(i) < n.as_bytes());
        let to = from + by_name[from..].partition_point(|i| name(i) == n.as_bytes());
        by_name[from..to].iter().copied()
    }
    fn hold_lines(&self) -> &[HoldLine] { self.some(Outline::after_defs(&self.head), self.head.holds) }
    pub fn holds(&self) -> impl Iterator<Item = Hold<'_>> { self.hold_lines().iter().map(|h| Hold { of: h.of, name: self.text(h.name), holds: self.text(h.holds) }) }
    pub fn held(&self, of: u32, name: &str) -> Option<&str> {
        let all = self.hold_lines();
        all.binary_search_by(|h| (h.of, self.bytes_of(h.name)).cmp(&(of, name.as_bytes()))).ok().map(|i| self.text(all[i].holds))
    }
    pub fn bases(&self) -> impl Iterator<Item = Base<'_>> {
        let from = Outline::after_defs(&self.head) + self.head.holds as usize * wide::<HoldLine>();
        self.some::<BaseLine>(from, self.head.bases).iter().map(|b| Base { of: b.of, name: self.text(b.name), qualifier: self.maybe(b.qualifier) })
    }
    fn import_lines(&self) -> &[ImportLine] { self.some(Outline::after_bases(&self.head), self.head.imports) }
    fn names(&self) -> &[[Text; 2]] { self.some(Outline::after_bases(&self.head) + self.head.imports as usize * wide::<ImportLine>(), self.head.names) }
    pub fn import(&self, i: usize) -> Import<'_> { Import { x: self, line: &self.import_lines()[i] } }
    pub fn imports(&self) -> impl Iterator<Item = Import<'_>> { self.import_lines().iter().map(|line| Import { x: self, line }) }
    /// Whether one of these names may be written here. If not, it is not.
    pub fn says_any(&self, names: &FxHashSet<u32>) -> bool { self.some::<u32>(Outline::says_at(&self.head), self.head.says).iter().any(|s| names.contains(s)) }
    pub fn qualified_name(&self, i: u32) -> String { qualified_name(i, |i| { let d = self.def(i); (d.name, d.parent, d.owner) }) }
}

/// Bump when the shape of [`Outline`] changes. The sizes of its records are
/// part of the key, so that a field more or less is never read as another.
const OUTLINES: u64 = 0x0721 << 32 | (wide::<Head>() << 24 | wide::<Line>() << 18 | wide::<HoldLine>() << 12 | wide::<BaseLine>() << 6 | wide::<ImportLine>()) as u64;
fn outline_key(k: &FactKey) -> FactKey { beside(k, OUTLINES) }
/// Files of an earlier version that are larger are left out.
pub(crate) const LARGEST: usize = 3 << 20;
/// Bump when what is kept in [`Engine::bodies`] changes.
const BODIES: u64 = 0x0100;

/// The first bits of a key say what read the file, so that what an earlier
/// program read can be told from what is still of use.
const READER: u64 = 0xffff << 48;
pub(crate) fn key_of(reader: u64, rest: u64) -> u64 { reader & READER | rest & !READER }
pub(crate) fn beside(k: &FactKey, what: u64) -> FactKey { FactKey { extractor: key_of(k.extractor, mix(k.extractor ^ what)), ..*k } }
/// Who read what is in the cache.
const READERS: &str = "readers";

/// Facts on their way into the cache, as they are written.
pub(crate) type Put = [(FactKey, Vec<u8>); 2];
/// Part of the memory that is written at once, and files that are read at once.
const WRITE: u64 = 3;
const READ: usize = 2_048;

impl Engine {
    /// Those that the cache has, together in a few pieces of memory.
    pub(crate) fn outlines(&self, keys: &[FactKey]) -> Result<Vec<Option<Arc<Outline>>>> {
        let mut out = Vec::with_capacity(keys.len());
        for part in keys.chunks(READ) {
            let got = self.stores.facts.get_many(&part.iter().map(outline_key).collect::<Vec<_>>())?;
            let mut all: Vec<u32> = Vec::with_capacity(got.iter().flatten().map(|b| b.len() / 4).sum());
            let at: Vec<Option<usize>> = got.into_iter().map(|b| {
                let (b, at) = (b?, all.len());
                all.extend(b.chunks_exact(4).map(|b| u32::from_ne_bytes(b.try_into().expect("four bytes"))));
                Some(at)
            }).collect();
            let all = Arc::new(Part::new(self.stores.aside.keep(all)?)?);
            out.extend(at.into_iter().map(|at| Outline::read(&all, at?).map(Arc::new)));
        }
        Ok(out)
    }
    pub(crate) fn facts(&self, keys: &[FactKey]) -> Result<Vec<Option<Arc<FileFacts>>>> {
        let mut out = Vec::with_capacity(keys.len());
        for part in keys.chunks(READ) {
            out.par_extend(self.stores.facts.get_many(part)?.into_par_iter().map(|b| postcard::from_bytes(&b?).ok().map(Arc::new)));
        }
        Ok(out)
    }
    /// The name of each function in these versions of files, and hashes of its
    /// code and its text. A long history has very many versions, so no more is kept of them.
    pub(crate) fn bodies(&self, path: &str, blobs: &[BlobId]) -> Result<Vec<Option<Bodies>>> {
        let (Some(l), Some(extractor)) = (self.language(path), self.extractor(path)) else { return Ok(vec![None; blobs.len()]) };
        let keys: Vec<FactKey> = blobs.iter().map(|b| FactKey { blob: *b, extractor }).collect();
        let small: Vec<FactKey> = keys.iter().map(|k| beside(k, BODIES)).collect();
        let mut out: Vec<Option<Bodies>> = self.stores.facts.get_many(&small)?.into_par_iter().map(|b| postcard::from_bytes(&b?).ok()).collect();
        let of = |f: &FileFacts| -> Bodies { f.defs.iter().enumerate().filter(|(_, d)| d.kind.is_callable()).map(|(i, d)| (f.qualified_name(i), d.ast_hash, d.text_hash)).collect() };
        let need: Vec<usize> = (0..keys.len()).filter(|i| out[*i].is_none()).collect();
        for part in need.chunks(READ) {
            // What is indexed now was read already.
            let known = self.facts(&part.iter().map(|i| keys[*i]).collect::<Vec<_>>())?;
            let mut made: Vec<(usize, Bodies)> = part.iter().zip(&known).filter_map(|(i, f)| Some((*i, of(f.as_deref()?)))).collect();
            let rest: Vec<usize> = part.iter().zip(&known).filter(|(_, f)| f.is_none()).map(|(i, _)| *i).collect();
            if !rest.is_empty() && let Some(v) = &self.stores.vcs {
                let texts = v.blobs(&rest.iter().map(|i| blobs[*i]).collect::<Vec<_>>())?;
                made.par_extend(rest.par_iter().zip(texts).filter_map(|(i, b)| {
                    let b = b.filter(|b| b.len() < LARGEST)?;
                    let src = std::str::from_utf8(&b).ok()?;
                    Some((*i, of(&l.extract(path, src, &l.parse(path, src)?, &self.config.limits))))
                }));
            }
            self.stores.facts.put_many(&made.iter().map(|(i, b)| Ok((small[*i], postcard::to_allocvec(b).map_err(|e| Error::backend("facts", e))?))).collect::<Result<Vec<_>>>()?)?;
            for (i, b) in made { out[i] = Some(b); }
        }
        Ok(out)
    }
    /// What reads the files of all languages, and that as it is kept.
    pub(crate) fn readers(&self) -> Result<(Vec<u64>, Vec<u8>)> {
        let mut v: Vec<u64> = self.modules.languages.iter().map(|l| self.reader(&**l) & READER).collect();
        v.sort_unstable();
        let b = postcard::to_allocvec(&v).map_err(|e| Error::backend("facts", e))?;
        Ok((v, b))
    }
    /// Drop what earlier versions of the program read, which is of no use to
    /// this one. What views said (`kept`) does not depend on who read the files.
    pub(crate) fn drop_superseded(&self, kept: &FxHashSet<u64>) -> Result<()> {
        let (readers, now) = self.readers()?;
        if self.stores.facts.meta(READERS)?.is_some_and(|b| b == now) { return Ok(()); }
        self.stores.facts.retain(&|k| readers.binary_search(&(k.extractor & READER)).is_ok() || kept.contains(&k.extractor))?;
        self.stores.facts.set_meta(&[(READERS, &now)])
    }
    /// Facts as the cache has them, and their outline.
    pub(crate) fn put(&self, k: FactKey, f: &FileFacts) -> Result<Put> {
        Ok([(k, postcard::to_allocvec(f).map_err(|e| Error::backend("facts", e))?), (outline_key(&k), cast_slice(&Outline::write(f)).to_vec())])
    }
    /// Write what `make` hands over while it runs. If the cache is slower,
    /// `make` waits, so that little is in memory.
    pub(crate) fn writing<T>(&self, make: impl FnOnce(&(dyn Fn(Put) + Sync)) -> T) -> Result<T> {
        let most = self.config.limits.share(WRITE);
        let write = |all: Receiver<Put>| {
            let (mut part, mut size) = (vec![], 0);
            for p in all {
                size += p.iter().map(|x| x.1.len()).sum::<usize>();
                part.extend(p);
                if size > most { self.stores.facts.put_many(&part)?; part.clear(); size = 0; }
            }
            self.stores.facts.put_many(&part)
        };
        let (give, all) = sync_channel::<Put>(256);
        std::thread::scope(|s| {
            let w = s.spawn(move || write(all));
            // If writing failed no one listens any more; that is told below.
            let made = make(&|p| { let _ = give.send(p); });
            drop(give);
            w.join().expect("fact cache thread").map(|_| made)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> FileFacts {
        let def = |name: &str, signature: &str, parent, owner: Option<&str>| DefFact {
            name: name.into(), kind: if parent == Some(0) { SymbolKind::Method } else { SymbolKind::Class }, name_span: Span { start: 3, end: 9 }, span: Span { start: 0, end: 90 }, parent, owner: owner.map(Into::into),
            signature: signature.into(), params_hash: 7, exported: true, public: true, ast_hash: 1, text_hash: 1, shape_hash: 2, fingerprint: vec![], nodes: 3, metrics: vec![],
        };
        let reference = |name, qualifier, kind, in_def| RefFact { name, qualifier, span: Span { start: 1, end: 2 }, kind, in_def };
        let named = |name: &str, alias: &str| ImportedName { name: name.into(), alias: alias.into() };
        FileFacts {
            lang: "typescript".into(), names: ["Base", "ünï", "this.a.b", "x"].map(String::from).to_vec(), bytes: 1_234,
            defs: vec![def("Store", "class Store<T>", None, None), def("get", "get(k: string): T", Some(0), None), def("Again", "class Again", None, Some("")), def("get", "get()", Some(0), Some("Trait"))],
            refs: vec![reference(0, NONE, RefKind::Extends, 0), reference(1, 0, RefKind::Implements, 2), reference(3, NONE, RefKind::Call, 1), reference(0, NONE, RefKind::Extends, NONE)],
            imports: vec![
                ImportFact { specifier: "./a".into(), mechanism: ImportMechanism::ReExport, names: vec![named("*", "")], span: Span { start: 4, end: 5 }, in_def: None, exported: true, public: true, hidden: false },
                ImportFact { specifier: "ünï".into(), mechanism: ImportMechanism::Dynamic, names: vec![], span: Span { start: 6, end: 7 }, in_def: Some(1), exported: false, public: false, hidden: false },
                ImportFact { specifier: "./b".into(), mechanism: ImportMechanism::Static, names: vec![named("a", "b"), named("default", "x")], span: Span { start: 8, end: 9 }, in_def: None, exported: false, public: false, hidden: false },
            ],
            holds: vec![HoldFact { of: 0, name: "a".into(), holds: "Base".into() }, HoldFact { of: 0, name: "b".into(), holds: "x.y".into() }, HoldFact { of: NONE, name: "a".into(), holds: "ünï".into() }],
            ..Default::default()
        }
    }

    #[test]
    fn an_outline_says_what_the_facts_say() {
        let (f, empty) = (facts(), FileFacts { lang: "go".into(), ..Default::default() });
        // Several in one piece of memory, as they are read from the cache.
        let (a, b, c) = (Outline::write(&empty), Outline::write(&f), Outline::write(&empty));
        let all = Arc::new(Part::from([a.clone(), b.clone(), c.clone()].concat()));
        let read = |at| Outline::read(&all, at).unwrap();
        for e in [read(0), read(a.len() + b.len())] { assert_eq!((e.len(), e.imports().count(), e.named("x").count()), (0, 0, 0)); }
        for o in [read(a.len()), Outline::of(&f)] {
            assert_eq!((o.bytes(), o.len()), (1_234, 4));
            for (i, d) in o.defs() {
                let was = &f.defs[i as usize];
                assert_eq!((d.name, d.kind, d.name_span, d.parent, d.owner, d.params_hash), (&*was.name, was.kind, was.name_span, was.parent, was.owner.as_deref(), was.params_hash));
                assert_eq!(o.qualified_name(i), f.qualified_name(i as usize));
            }
            assert_eq!((o.def(0).signature, o.def(1).signature), ("class Store<T>", ""));
            assert_eq!((o.named("get").collect::<Vec<_>>(), o.named("Again").collect::<Vec<_>>(), o.named("ge").count()), (vec![1, 3], vec![2], 0));
            assert_eq!(o.imports().map(|i| i.fact()).collect::<Vec<_>>(), f.imports);
            assert_eq!(o.holds().map(|h| (h.of, h.name, h.holds)).collect::<Vec<_>>(), f.holds.iter().map(|h| (h.of, &*h.name, &*h.holds)).collect::<Vec<_>>());
            assert_eq!((o.held(0, "b"), o.held(NONE, "a"), o.held(1, "a")), (Some("x.y"), Some("ünï"), None));
            assert_eq!(o.bases().map(|b| (b.of, b.name, b.qualifier)).collect::<Vec<_>>(), [(0, "Base", None), (2, "ünï", Some("Base"))]);
            let says = |n: &str| o.says_any(&FxHashSet::from_iter([said(n)]));
            assert!(says("ünï") && says("b") && !says("Store"));
        }
    }
    #[test]
    fn a_cut_outline_is_none() {
        let whole = Outline::write(&facts());
        for n in 0..whole.len() { assert!(Outline::read(&Arc::new(Part::from(whole[..n].to_vec())), 0).is_none(), "{n}"); }
    }
    #[test]
    fn a_damaged_outline_is_none() {
        let read = |at: usize, to: u32| { let mut w = Outline::write(&facts()); w[at] = to; Outline::read(&Arc::new(Part::from(w)), 0) };
        let parent = |i: usize| wide::<Head>() + i * wide::<Line>() + std::mem::offset_of!(Line, parent) / 4;
        assert!(read(parent(0), 2).is_some(), "a parent may come later");
        for (what, at, to) in [("is around itself", parent(1), 1), ("a circle of two", parent(0), 1), ("no such parent", parent(1), 1_919_905_893), ("no such name", wide::<Head>() + 4 * wide::<Line>(), 97)] {
            assert!(read(at, to).is_none(), "{what}");
        }
    }
}
