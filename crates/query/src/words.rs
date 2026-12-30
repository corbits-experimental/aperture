//! What a module adds to the language: words, and the relations behind them.
//! The grammar knows none of these.

use crate::plan::{Set, Source, Test};
use aperture_model::Limits;

/// What sort of thing something is: `function`, `file`, `commit`…
pub type Type = &'static str;

/// `functions`: a set that needs nothing else. In every `word`, the first
/// spelling is the word; those after a bar are refused with it as the remedy.
/// Kinds of the same word are one kind that holds several types.
pub struct Kind { pub word: &'static str, pub gives: Type, pub set: Set }
/// `f calls g`: a link from the first to the second, or with `back` the facts
/// have them the other way round. There is one verb for each relation, and what
/// is asked the other way round is said the other way round: `g calls f`.
///
/// `calls+` is a chain of at least one link. A verb that leads from one thing
/// to others of its sort needs nothing for that; what else can be at the ends
/// has an entry of its own with `chain`.
///
/// A verb for fewer types than another of the same word is for what surely is
/// of these types: `files f where f uses g` counts all code in a file, but
/// `anything f where f uses g` only the code outside its functions.
pub struct Verb { pub word: &'static str, pub of: &'static [Type], pub to: &'static [Type], pub rel: &'static str, pub back: bool, pub chain: Option<Chain> }
/// An entity-valued column. Relation lookup preserves identity across joins.
pub struct Endpoint { pub of:Type, pub word:&'static str, pub target:Type, pub rel:&'static str }
impl Words {
    pub fn endpoint(&self, types:&[Type], word:&str)->Option<&Endpoint>{
        self.endpoints.iter().find(|e|e.word==word && types==[e.of])
    }
    /// Endpoint metadata determines identity even for suppliers that registered
    /// the display label as a text property.
    pub(crate) fn property_sort(&self, p: &Prop) -> Sort {
        self.endpoint(p.of, proper(p.word)).map_or(p.sort, |e| Sort::Endpoint(e.target))
    }
}
impl Words {
    /// `x.WORD` is a thing too: what closest around `x` is one.
    pub fn around(&self, w: &str) -> bool { matches!(w, "function" | "file") || self.endpoints.iter().any(|e|e.word==w) }
}
impl Verb { pub fn new(word: &'static str, of: &'static [Type], to: &'static [Type], rel: &'static str) -> Self { Verb { word, of, to, rel, back: false, chain: None } } }
/// Links from thing to thing, `rel` or else those of the verb, and one more at
/// the end of the object (`first`) or of the subject (`last`). Facts of such an
/// end are either `(inner, outer)`, or with `true` they are links that count by
/// themselves, `(subject, object)`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Chain { pub rel: &'static str, pub first: Option<(&'static str, bool)>, pub last: Option<(&'static str, bool)> }
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sort { Json, Text, Path, Number, YesNo, Date, Endpoint(Type), /// Text with few values, so that one that is nowhere is a mistake.
    Choice }
/// `lines`; `old` says where the value at another revision is, and in which
/// column the revision.
pub struct Prop { pub word: &'static str, pub of: &'static [Type], pub sort: Sort, pub from: Source, pub old: Option<(Source, usize)> }
/// `changed since main`: facts `(revision, thing, ...)` that pass.
pub struct Since { pub word: &'static str, pub of: &'static [Type], pub rel: &'static str, pub tests: Vec<(usize, Test)> }
/// `in X`: facts `(inner, outer)`. What `nests` is in a set of its own sort
/// when it stands inside one of them, not only when it is one.
pub struct Within { pub nests: bool, pub of: &'static [Type], pub gives: &'static [Type], pub rel: &'static str }
/// `call path from A to B`: which links a path of this name follows, and
/// whether standing at both ends already is one.
pub struct Along { pub word: &'static str, pub of: &'static [Type], pub rel: &'static str, pub rests: bool, pub steps: Option<Steps> }
/// For a path whose steps are not the things at its ends. A path from A starts
/// at the steps that `enter` gives for A. It passes B if the spot at which a
/// step `stands` is one that B `takes`, and likewise what is avoided if it is
/// one that this `covers`. `loose` and `enter_loose` are the same links as if
/// all were certain: so what is avoided is known for each step, however sure
/// it is that the path gets there. `guess` has the links that rest on a guess:
/// a path without one is `likely`, though something on the way can prevent it.
#[derive(Clone, Copy, Debug)]
pub struct Steps { pub enter: &'static str, pub stands: &'static str, pub takes: &'static str, pub covers: &'static str, pub loose: &'static str, pub enter_loose: &'static str, pub guess: Option<&'static str>, pub near: Option<Near> }
/// Of a path that cannot go everywhere: `any` links a thing to whatever stands
/// where a path from or to it can go, and `all` to every one there of a kind
/// that would take the whole project to list. It saves work and changes no
/// answer.
#[derive(Clone, Copy, Debug)]
pub struct Near { pub any: &'static str, pub all: &'static [(Type, &'static str)] }
/// What a text in quotes names: the things whose facts in `rel` pass `with`
/// and have the text in one of `cols`.
pub struct Named { /// The column with the file that each is in, if a name can be told from
    /// others by it.
    pub place: Option<usize>, pub path: bool, pub fits: fn(&Words, &str) -> bool, pub gives: &'static [Type], pub rel: &'static str, pub with: Vec<(usize, Test)>, pub cols: &'static [usize],
    /// The same where the file is known.
    pub there: &'static [usize] }
/// How something was, or might be, said that has one other way: refused, with
/// that way as the remedy. A verb may end in `+`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Was {
    /// `callers of X`: this kind, of which each does so to X.
    Doer(&'static str, &'static str),
    /// `callees of X`: this kind, to each of which X does so.
    Done(&'static str, &'static str),
    /// `members of X`: this kind, in X. `file of X`: this kind, which X is in.
    Inner(&'static str), Outer(&'static str),
    /// `called by`, `reaches`.
    Passive(&'static str), Active(&'static str),
    Say(&'static str),
}
/// Things that hold others: where a function is needed, a file will do.
pub struct Holds { pub of: Type, pub gives: Type, pub rel: &'static str }

#[derive(Default)]
pub struct Words { pub endpoints:Vec<Endpoint>, pub kinds: Vec<Kind>, pub verbs: Vec<Verb>, pub props: Vec<Prop>, pub since: Vec<Since>, pub holds: Vec<Holds>, pub within: Vec<Within>, pub along: Vec<Along>, pub named: Vec<Named>,
    pub was: Vec<(&'static str, Was)>,
    /// What a thing of this type is shown with unless a query says what to
    /// show: a commit without who and when says little.
    pub beside: Vec<(Type, &'static [&'static str])>,
    /// Words that will mean something one day, and what is missing.
    pub later: Vec<(&'static str, &'static str)>,
    /// Of files: a text that ends so is a path and no name.
    pub extensions: Vec<&'static str>,
    pub limits: Limits }
pub fn spelled(word: &str, w: &str) -> bool { word.split('|').any(|x| x == w) }
pub fn proper(word: &'static str) -> &'static str { word.split('|').next().unwrap_or(word) }
impl Words {
    pub fn add(&mut self, o: Words) {
        self.endpoints.extend(o.endpoints); self.kinds.extend(o.kinds); self.verbs.extend(o.verbs); self.props.extend(o.props); self.since.extend(o.since); self.holds.extend(o.holds); self.within.extend(o.within); self.along.extend(o.along); self.named.extend(o.named);
        self.was.extend(o.was); self.beside.extend(o.beside); self.later.extend(o.later); self.extensions.extend(o.extensions);
        // What one module lacks another may bring.
        let mut later = std::mem::take(&mut self.later);
        later.retain(|l| !self.is_word(l.0) && !self.along.iter().any(|a| a.word == l.0));
        self.later = later;
    }
    /// Does this look like a path rather than a name?
    pub fn is_path(&self, s: &str) -> bool { s.contains('/') || s.rsplit_once('.').is_some_and(|(_, e)| self.extensions.contains(&e)) }
    pub fn kind(&self, w: &str) -> Option<&Kind> { self.kinds.iter().find(|k| spelled(k.word, w)) }
    /// All that kinds of this word hold.
    pub fn kinds_of(&self, w: &str) -> Option<(Set, Vec<Type>)> {
        let all: Vec<&Kind> = self.kinds.iter().filter(|k| spelled(k.word, w)).collect();
        let mut sets: Vec<&Set> = vec![];
        for k in &all { if !sets.contains(&&k.set) { sets.push(&k.set); } }
        Some((sets.into_iter().cloned().reduce(Set::or)?, all.iter().map(|k| k.gives).collect()))
    }
    /// Does no other kind hold what this one does? Then all of its sort are one.
    pub fn only(&self, w: &str) -> bool { self.kind(w).is_some_and(|k| self.kinds.iter().filter(|o| o.gives == k.gives).count() == 1) }
    /// The word to say for this one. Other names only help to find it: they are
    /// never shown.
    pub fn right<'a>(&self, w: &'a str) -> &'a str {
        let mut all = self.kinds.iter().map(|k| k.word).chain(self.props.iter().map(|p| p.word)).chain(self.verbs.iter().map(|v| v.word)).filter(|x| spelled(x, w)).map(proper);
        let first = all.next();
        if first.is_none() || first == Some(w) || all.any(|x| x == w) { w } else { first.unwrap_or(w) }
    }
    /// The property that this word names; a word that is right for some types
    /// is taken as it is.
    pub fn prop(&self, w: &str) -> Option<&'static str> { let all = || self.props.iter().filter(|p| spelled(p.word, w)).map(|p| proper(p.word)); all().find(|p| *p == w).or_else(|| all().next()) }
    /// The longest of these phrases that starts here: its proper form, and
    /// how many words it takes.
    fn phrase<'a>(all: impl Iterator<Item = &'a &'static str>, next: &[&str]) -> Option<(&'static str, usize)> {
        all.flat_map(|p| p.split('|').map(|x| (proper(p), x))).filter(|(_, x)| { let n = x.split(' ').count(); next.len() >= n && x.split(' ').eq(next[..n].iter().copied()) }).map(|(p, x)| (p, x.split(' ').count())).max_by_key(|x| x.1)
    }
    pub fn verb(&self, next: &[&str]) -> Option<(&'static str, usize)> { Self::phrase(self.verbs.iter().map(|v| &v.word), next) }
    pub fn was(&self, next: &[&str]) -> Option<(Was, usize)> {
        self.was.iter().flat_map(|(p, w)| p.split('|').map(move |x| (x, *w))).filter(|(x, _)| x.split(' ').count() <= next.len() && x.split(' ').zip(next).all(|(a, b)| a == *b)).map(|(x, w)| (w, x.split(' ').count())).max_by_key(|x| x.1)
    }
    pub fn since(&self, next: &[&str]) -> Option<(&'static str, usize)> { Self::phrase(self.since.iter().map(|v| &v.word), next) }
    pub fn is_word(&self, w: &str) -> bool { self.kind(w).is_some() || self.props.iter().any(|p| spelled(p.word,w) && !p.from.rel.starts_with("assertion:")) || self.verbs.iter().any(|v| spelled(v.word, w)) }
    pub fn all(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = self.kinds.iter().map(|k| k.word).chain(self.props.iter().map(|k| k.word)).chain(self.verbs.iter().map(|k| k.word)).map(proper).collect();
        v.sort_unstable();
        v.dedup();
        v
    }
    /// Every word, for the help page.
    pub fn help(&self) -> String {
        let list = |v: Vec<(&'static str, Vec<Type>)>| -> String {
            let mut by: Vec<(&str, Vec<Type>)> = vec![];
            for (w, t) in v { let w = proper(w); match by.iter_mut().find(|b| b.0 == w) { Some(b) => for t in t { if !b.1.contains(&t) { b.1.push(t); } }, None => by.push((w, t)) } }
            let mut groups: Vec<(Vec<Type>, Vec<&str>)> = vec![];
            for (w, mut t) in by { t.sort_unstable(); t.dedup(); match groups.iter_mut().find(|g| g.0 == t) { Some(g) => g.1.push(w), None => groups.push((t, vec![w])) } }
            groups.iter().map(|(t, w)| format!("- {}: {}\n", t.join(", "), w.iter().map(|w| format!("`{w}`")).collect::<Vec<_>>().join(" "))).collect()
        };
        // Who does so to what.
        let mut verbs: Vec<(Vec<Type>, String, Vec<Type>)> = vec![];
        for v in self.verbs.iter().filter(|v| v.chain.is_none()) {
            let w = format!("`{}`", proper(v.word));
            if verbs.iter().any(|o| o.1 == w && v.of.iter().all(|t| o.0.contains(t)) && v.to.iter().all(|t| o.2.contains(t))) { continue; }
            match verbs.iter_mut().find(|o| o.1 == w && (o.0 == v.of || o.2 == v.to)) { Some(o) => { for t in v.of { if !o.0.contains(t) { o.0.push(t); } } for t in v.to { if !o.2.contains(t) { o.2.push(t); } } } None => verbs.push((v.of.to_vec(), w, v.to.to_vec())) }
        }
        let mut all: Vec<(Vec<Type>, String, Vec<Type>)> = vec![];
        for v in verbs { match all.iter_mut().find(|o| o.1 == v.1 && o.0 == v.0) { Some(o) => o.2.extend(v.2), None => all.push(v) } }
        let mut kinds: Vec<&str> = self.kinds.iter().map(|k| proper(k.word)).collect();
        let mut seen = vec![];
        kinds.retain(|k| { let new = !seen.contains(k); seen.push(*k); new });
        format!("**Kinds:** {}\n\n**Verbs:**\n{}\n**Properties**, by what has them:\n{}\n**`… since REV`**:\n{}",
            kinds.iter().map(|k| format!("`{k}`")).collect::<Vec<_>>().join(" "),
            all.iter().map(|(of, w, to)| format!("- {} {w} {}\n", of.join(", "), to.join(", "))).collect::<String>(),
            list(self.props.iter().map(|n| (n.word, n.of.to_vec())).collect()), list(self.since.iter().map(|n| (n.word, n.of.to_vec())).collect()))
    }
}
