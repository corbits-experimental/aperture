//! Functions, types, files and directories, and how they use each other.

use super::*;
use aperture_core::Abilities;
use crate::net::Draft;
use crate::plan::{Set, Source, Test};
use crate::words::*;
use rayon::prelude::*;
use rustc_hash::FxHashSet;

const CODE: &[Type] = &["function", "type", "symbol", "file"];
const ALL: &[Type] = &["function", "type", "symbol", "file", "directory"];
fn is(s: &str) -> Test { Test::Is(Val::text(s)) }
fn on() -> Test { Test::Is(Val::Int(1)) }
fn kind(k: &str) -> Set { Set::from("things", vec![(1, is(k))], 0) }
fn prop(word: &'static str, of: &'static [Type], sort: Sort, rel: &str, col: usize) -> Prop { Prop { word, of, sort, from: Source::new(rel, col), old: None } }
fn directory(s: &Setting, d: &str) -> u32 { s.make("directory", d, d, None) }

/// What there is.
pub struct Symbols;
impl Supplier for Symbols {
    fn reproducible(&self, rel: &str) -> bool { rel == "things" }
    fn words(&self) -> Words {
        let measure = |word: &'static str, name: &str, old: bool| Prop { word, of: &["function"], sort: Sort::Number, from: Source { with: vec![(1, Val::text(name))], ..Source::new("measures", 2) }, old: old.then(|| (Source { with: vec![(2, Val::text(name))], key: 1, col: 3, rel: "before".into() }, 0)) };
        let old = |mut p: Prop, name: &str| { p.old = Some((Source { with: vec![(2, Val::text(name))], key: 1, col: 3, rel: "before".into() }, 0)); p };
        let file = |w: &Words, s: &str| w.is_path(s);
        fn dir(w: &Words, s: &str) -> bool { w.is_path(s) && !s.contains(['*', '?']) && !w.is_path(s.trim_end_matches('/').rsplit('/').next().unwrap_or(s)) }
        fn name(w: &Words, s: &str) -> bool { !w.is_path(s) }
        Words {
            extensions: vec!["json", "toml", "md", "css", "html", "yaml", "yml"],
            kinds: vec![
                Kind { word: "functions|function|methods", gives: "function", set: kind("function") }, Kind { word: "types|type|classes", gives: "type", set: kind("type") },
                Kind { word: "files", gives: "file", set: kind("file") }, Kind { word: "directories|folders", gives: "directory", set: kind("directory") },
                Kind { word: "comments", gives: "comment", set: kind("comment") },
                // The code outside functions in a file of tests is a test too.
                Kind { word: "tests", gives: "function", set: Set::from("things", vec![(1, is("function")), (9, on())], 0) }, Kind { word: "tests", gives: "file", set: Set::from("things", vec![(1, is("file")), (9, on())], 0) },
            ].into_iter().chain(["function", "type", "symbol"].into_iter().flat_map(|gives| ["symbols|members", "anything"].map(|word| Kind { word, gives, set: Set::from("things", vec![(8, on())], 0) })))
            .chain([Kind { word: "anything", gives: "file", set: kind("file") }]).collect(),
            props: vec![
                prop("name", ALL, Sort::Text, "things", 2), prop("qname", ALL, Sort::Text, "things", 3), old(prop("path|filepath|filename", &["function", "type", "symbol", "file", "directory", "comment"], Sort::Path, "things", 4), "path"),
                old(prop("file", &["function", "type", "symbol", "file", "comment"], Sort::Path, "things", 4), "path"), old(prop("directory|dir|folder", &["function", "type", "symbol", "file", "comment", "directory"], Sort::Path, "things", 5), "directory"), prop("language", &["function", "type", "symbol", "file", "comment"], Sort::Choice, "things", 6),
                prop("generated|is_generated", CODE, Sort::YesNo, "generated", 1), prop("function", &["function", "type", "symbol", "comment"], Sort::Text, "enclosing", 1), prop("line", &["function", "type", "symbol", "comment"], Sort::Number, "things", 10), prop("kind", ALL, Sort::Choice, "things", 12), prop("reexported", &["function", "type", "symbol"], Sort::YesNo, "reexported", 1), prop("body", &["function"], Sort::Text, "bodies", 1),
                old(prop("exported|is_exported", &["function", "type", "symbol"], Sort::YesNo, "things", 7), "exported"), prop("public|is_public", &["function", "type", "symbol"], Sort::YesNo, "public", 1), prop("is_test|test", &["function", "type", "symbol", "file", "comment"], Sort::YesNo, "things", 9),
                old(prop("lines|loc|line_count", CODE, Sort::Number, "things", 11), "lines"), prop("text|content", &["comment"], Sort::Text, "texts", 1), prop("shape", &["function"], Sort::Number, "shapes", 1),
                old(prop("signature|sig", &["function", "type", "symbol"], Sort::Text, "signatures", 1), "signature"),
                measure("complexity|cyclomatic", "complexity", true), measure("cognitive", "cognitive", true), measure("nesting", "nesting", true), measure("parameters|params|param_count|arity", "parameters", true),
            ],
            was: vec![
                ("members", Was::Inner("symbols")), ("symbols", Was::Inner("symbols")), ("file", Was::Outer("files")), ("files", Was::Inner("files")), ("function|functions|methods", Was::Inner("functions")), ("type|types", Was::Inner("types")), ("comments", Was::Inner("comments")),
                ("directory|directories|folder", Was::Say("f.directory, which is text, or: directories d where f in d")),
            ],
            within: vec![Within { nests: false, of: &["function", "type", "symbol", "comment", "file"], gives: &["directory", "file"], rel: "inside" }, Within { nests: false, of: &["function", "type", "symbol", "comment"], gives: &["function", "type"], rel: "inside" }, Within { nests: false, of: &["directory"], gives: &["directory"], rel: "inside" }, Within { nests: false, of: &["function", "symbol"], gives: &["type"], rel: "memberof" }],
            named: vec![
                Named { place: None, path: true, fits: file, gives: &["file"], rel: "things", with: vec![(1, is("file"))], cols: &[4], there: &[4] }, Named { place: None, path: true, fits: dir, gives: &["directory"], rel: "things", with: vec![(1, is("directory"))], cols: &[4], there: &[4] },
                Named { place: Some(4), path: false, fits: name, gives: &["function", "type", "symbol"], rel: "things", with: vec![(8, on())], cols: &[2, 3], there: &[13, 3] },
            ],
            later: vec![("notes", "notes are not among the facts of the language; use `aperture notes`"), ("findings", "no supplier brings findings; use `aperture analyze problems`")],
            ..Default::default()
        }
    }
    fn relations<'a>(&self, s: &'a Setting<'a>, db: &mut Database<'a>) {
        let (g, around, tests) = (&s.graph, &s.around, s.cx.tests);
        let n = g.len();
        let node = move |i: u32| g.is(i as usize).then(|| g.at(i as usize));
        db.add(Told::new("things", &["thing", "kind", "name", "qname", "path", "directory", "language", "exported", "symbol", "test", "line", "lines", "sort", "called"], n, move |i, ask, take| {
            let me = Val::Id(i);
            let text = |c, t: &str| ask.text(c, t);
            let number = |c, n: &dyn Fn() -> i64| Val::Int(if ask.wants(c) { n() } else { 0 });
            let Some(n) = node(i) else {
                let d = s.made(i)?.key;
                let (name, up) = (d.rsplit('/').next().unwrap_or(&d), above(&d).next().filter(|_| d != ".").unwrap_or("."));
                take(&[me, text(1, "directory")?, text(2, name)?, text(3, &d)?, text(4, &d)?, text(5, up)?, text(6, "")?, yes(false), yes(false), yes(false), Val::Int(0), Val::Int(0), text(12, "directory")?, text(13, name)?]);
                return Some(());
            };
            let (file, symbol) = (n.kind == NodeKind::File, n.kind == NodeKind::Symbol);
            let kind = match n.kind { NodeKind::File => "file", NodeKind::Comment => "comment", NodeKind::Symbol if callable(&n) => "function", NodeKind::Symbol if is_type(&n) => "type", NodeKind::Symbol => "symbol", _ => return None };
            let name = || if file { n.path().rsplit('/').next().unwrap_or("") } else { n.name() };
            take(&[me, text(1, kind)?, ask.say(2, name)?, ask.say(3, || if n.qname().is_empty() { name() } else { n.qname() })?, ask.say(4, || n.path())?, ask.say(5, || above(n.path()).next().unwrap_or("."))?, ask.say(6, || n.lang())?, yes(n.exported), yes(symbol),
                number(9, &|| if symbol { tests.symbol(&n) } else { tests.file(n.path()) } as i64), Val::Int(n.line as i64),
                number(11, &|| if file { metric(&n, "lines").map_or(n.end_line, |l| l as u32) } else { n.end_line.saturating_sub(n.line) + 1 } as i64), text(12, if symbol { n.sub() } else { kind })?,
                // By its last name alone, unless that is all of another's name in this file.
                ask.say(13, || if n.qname() != n.name() && !n.qname().is_empty() && g.in_file(n.path()).any(|(_, o)| o.kind == NodeKind::Symbol && o.qname() == n.name()) { "" } else { name() })?]);
            Some(())
        }).more(move || g.files().flat_map(|(_, n)| above(n.path())).collect::<std::collections::BTreeSet<_>>().into_iter().map(|d| directory(s, d)).collect()));
        db.add(Told::new("texts", &["thing", "text"], n, move |i, ask, take| { let n = node(i).filter(|n| n.kind == NodeKind::Comment)?; take(&[Val::Id(i), ask.text(1, n.text())?]); Some(()) }));
        // Worked out once, and only if somebody asks.
        let surface = std::sync::OnceLock::new();
        db.add(Told::new("public", &["symbol", "yes"], n, move |i, _, take| {
            node(i).filter(|n| n.kind == NodeKind::Symbol)?;
            let known: &Option<std::sync::Arc<aperture_core::surface::Surface>> = surface.get_or_init(|| s.cx.surface().ok());
            take(&[Val::Id(i), known.as_ref().and_then(|x| x.is_public(g, s.cx.files, i as usize)).map_or(Val::Unknown, yes)]);
            Some(())
        }).open(1));
        db.add(Told::new("generated", &["thing", "yes"], n, move |i, _, take| { let n = node(i).filter(|n| matches!(n.kind, NodeKind::File | NodeKind::Symbol))?; take(&[Val::Id(i), yes(is_generated(&n))]); Some(()) }));
        db.add(Told::new("shapes", &["function", "shape"], n, move |i, _, take| { let n = node(i).filter(callable)?; take(&[Val::Id(i), Val::Int(n.shape_hash() as i64)]); Some(()) }));
        db.add(Told::new("signatures", &["symbol", "signature"], n, move |i, ask, take| { let n = node(i).filter(|n| n.kind == NodeKind::Symbol && !n.signature().is_empty())?; take(&[Val::Id(i), ask.text(1, n.signature())?]); Some(()) }));
        db.add(Told::new("measures", &["function", "name", "value"], n, move |i, ask, take| {
            let n = node(i).filter(callable)?;
            let a: serde_json::Value = serde_json::from_str(n.attrs()).unwrap_or_default();
            for (k, v) in a.as_object()? { if let (Some(k), Some(v)) = (ask.text(1, k), v.as_f64()) { take(&[Val::Id(i), k, Val::Int(v.round() as i64)]); } }
            Some(())
        }));
        db.add(Told::new("infile", &["thing", "file"], n, move |i, _, take| { let n = node(i).filter(|n| !n.path().is_empty())?; take(&[Val::Id(i), Val::Id(around.file(n.path())?)]); Some(()) }));
        db.add(Linked::new("memberof", ["member", "type"], move || Ok(Draft::certain(g.nodes().filter(|(_, n)| is_type(n)).flat_map(|(i, t)| {
            // In Rust and Go they stand elsewhere, under the type's name.
            let direct = g.out(i).filter(|(e, _)| e.kind == EdgeKind::Contains).map(|x| x.1);
            let apart = g.inc(i).filter(move |(_, j)| g.at(*j).sub() == "impl" && g.at(*j).name() == t.name()).flat_map(|(_, j)| g.out(j).filter(|(e, _)| e.kind == EdgeKind::Contains).map(|x| x.1));
            direct.chain(apart).filter(|j| g.at(*j).kind == NodeKind::Symbol).map(move |j| (j as u32, i as u32))
        })))));
        db.add(Inside(s));
        db.add(Closest(s, true));
        db.add(Closest(s, false));
        db.add(Told::new("enclosing", &["thing", "function"], n, move |i, ask, take| {
            node(i)?;
            let f = g.at(closest(s, i, true)? as usize);
            take(&[Val::Id(i), ask.text(1, if f.qname().is_empty() { f.name() } else { f.qname() })?]);
            Some(())
        }));
    }
}

/// The function, or the file, that `i` stands in.
fn closest(s: &Setting, i: u32, function: bool) -> Option<u32> {
    let (f, span) = s.at(i)?;
    if !function { return Some(f); }
    if i == f { return None; }
    let g = &s.graph;
    s.around.all(g.at(f as usize).path(), span, false).into_iter().filter(|o| *o != i && callable(&g.at(*o as usize))).min_by_key(|o| s.at(*o).map_or(u32::MAX, |x| x.1.end - x.1.start))
}
/// `aroundfunction(thing, function)` and `aroundfile(thing, file)`.
struct Closest<'a>(&'a Setting<'a>, bool);
impl Relation for Closest<'_> {
    fn name(&self) -> &str { if self.1 { "aroundfunction" } else { "aroundfile" } }
    fn columns(&self) -> &[&'static str] { &["thing", "around"] }
    fn cost(&self, known: &[bool]) -> Option<f64> { match known { [true, _] => Some(1.0), [_, true] => Some(60.0), _ => None } }
    fn rows(&self, known: &[Option<Val>], _: &[bool], take: Take) -> Result<()> {
        let s = self.0;
        match (&known[0], &known[1]) {
            (Some(Val::Id(i)), o) => if let Some(x) = closest(s, *i, self.1).map(Val::Id) && o.as_ref().is_none_or(|o| *o == x) { take(&[Val::Id(*i), x], true); },
            (None, Some(Val::Id(o))) => if let Some((f, _)) = s.at(*o) {
                for i in s.nodes_in(f).into_iter().chain(s.made_in(f).into_iter().map(|x| x.0)).collect::<Vec<_>>() { if closest(s, i, self.1) == Some(*o) { take(&[Val::Id(i), Val::Id(*o)], true); } }
            },
            _ => {}
        }
        Ok(())
    }
}

/// `inside(inner, outer)`: smaller code within larger, files in directories.
/// Knows of places only once something has found them, so both ends must have
/// been worked out before.
struct Inside<'a>(&'a Setting<'a>);
impl Inside<'_> {
    fn outer(&self, i: u32) -> Vec<u32> {
        let s = self.0;
        if let Some(m) = s.made(i).filter(|m| m.at.is_none()) { return if m.sort == "directory" && m.key != "." { above(&m.key).map(|d| directory(s, d)).collect() } else { vec![] }; }
        let Some((f, span)) = s.at(i) else { return vec![] };
        let path = &s.graph.at(f as usize).path();
        let mut out: Vec<u32> = above(path).map(|d| directory(s, d)).collect();
        if i == f { return out; }
        out.push(f);
        out.extend(s.around.all(path, span, false));
        out.extend(s.made_in(f).into_iter().filter(|(_, o)| o.start <= span.start && span.end <= o.end && o.end - o.start != span.end - span.start).map(|x| x.0));
        out
    }
}
impl Relation for Inside<'_> {
    fn name(&self) -> &str { "inside" }
    fn columns(&self) -> &[&'static str] { &["inner", "outer"] }
    fn cost(&self, known: &[bool]) -> Option<f64> { match known { [true, _] => Some(6.0), [_, true] => Some(60.0), _ => None } }
    fn rows(&self, known: &[Option<Val>], _: &[bool], take: Take) -> Result<()> {
        let s = self.0;
        match (&known[0], &known[1]) {
            (Some(Val::Id(i)), o) => for x in self.outer(*i) { let x = Val::Id(x); if o.as_ref().is_none_or(|o| *o == x) { take(&[Val::Id(*i), x], true); } },
            (None, Some(Val::Id(o))) => {
                let mut give = |i: u32| if i != *o { take(&[Val::Id(i), Val::Id(*o)], true) };
                let whole = |f: u32, give: &mut dyn FnMut(u32)| { for i in s.nodes_in(f) { give(i); } for (i, _) in s.made_in(f) { give(i); } };
                match s.at(*o) {
                    Some((f, _)) if f == *o => whole(f, &mut give),
                    Some((f, span)) => {
                        let p = &s.graph.at(f as usize).path();
                        for i in s.around.all(p, span, true) { give(i); }
                        for i in s.nodes_in(f) { let n = &s.graph.at(i as usize); if n.kind != NodeKind::File && !callable(n) && !is_type(n) && span.start <= n.start && n.end <= span.end { give(i); } }
                        for (i, x) in s.made_in(f) { if span.start <= x.start && x.end <= span.end && x.end - x.start != span.end - span.start { give(i); } }
                    }
                    None => if let Some(d) = s.made(*o).filter(|m| m.sort == "directory") {
                        let holds = |p: &str| above(p).any(|a| a == d.key);
                        let dirs: FxHashSet<&str> = s.graph.files().flat_map(|(_, n)| above(&n.path())).filter(|p| *p != "." && holds(p)).collect();
                        for d in dirs { give(directory(s, d)); }
                        for (i, n) in s.graph.nodes() { if !n.path().is_empty() && holds(&n.path()) { give(i as u32); } }
                        for (f, n) in s.graph.files() { if holds(&n.path()) { for (i, _) in s.made_in(f as u32) { give(i); } } }
                    },
                }
            }
            _ => return Err(Error::invalid("`inside` needs one of its ends")),
        }
        Ok(())
    }
}

/// Who calls, uses, imports and implements what.
pub struct Links;
impl Supplier for Links {
    fn graph_local(&self,rel:&str)->bool{ self.reproducible(rel) }
    fn import_filter(&self,rel:&str)->Option<ImportFilter>{
        (rel=="imports").then_some(|_,_|Some(true))
    }
    fn reproducible(&self, rel: &str) -> bool { matches!(rel,"imports"|"calls"|"uses"|"supertypes") }
    fn words(&self) -> Words {
        const WHO: &[Type] = &["function", "file"];
        const F: &[Type] = &["function"];
        const T: &[Type] = &["type"];
        const USED: &[Type] = &["function", "type", "symbol"];
        const USER: &[Type] = &["function", "type", "symbol", "file"];
        const FILE: &[Type] = &["file"];
        const DIR: &[Type] = &["directory"];
        let verb = Verb::new;
        let chain = |word, of, to, rel, first, last| Verb { chain: Some(Chain { rel: "", first, last }), ..Verb::new(word, of, to, rel) };
        let mut verbs = vec![
            verb("calls|call", WHO, F, "calls"), verb("calls|call", WHO, T, "makes"), verb("calls|call", FILE, F, "filecalls"), verb("calls|call", FILE, T, "filemakes"),
            verb("uses|use|references", USER, USED, "uses"), verb("uses|use|references", FILE, USED, "fileuses"), chain("uses|use|references", FILE, USED, "uses", None, Some(("fileuses", true))),
            verb("imports|import", FILE, FILE, "imports"), verb("imports|import", DIR, DIR, "dirimports"), verb("imports|import", FILE, DIR, "someimports"), verb("imports|import", DIR, FILE, "someimports"),
            chain("imports|import", FILE, DIR, "imports", Some(("someimports", true)), None), chain("imports|import", DIR, FILE, "imports", None, Some(("someimports", true))),
            verb("implements|implement|extends|extend", T, T, "supertypes"),
        ];
        // To reach a file, type or directory is to reach what is in it, or to
        // make one; and they reach what is reached from in there.
        let whole = [(FILE, "infile"), (T, "holder"), (DIR, "indirs")];
        for (of, last) in [(WHO, None)].into_iter().chain(whole.map(|(t, r)| (t, Some((r, false))))) {
            for (to, first) in [(WHO, None)].into_iter().chain(whole.map(|(t, r)| (t, Some((r, false))))).chain([(T, Some(("makes", true)))]) {
                if first.is_some() || last.is_some() { verbs.push(chain("calls|call", of, to, "calls", first, last)); }
            }
        }
        Words {
            verbs, along: vec![Along { word: "call", of: WHO, rel: "calls", rests: true, steps: None }],
            was: vec![
                ("callers|caller", Was::Doer("anything", "calls")), ("callees", Was::Done("functions", "calls")), ("users|references", Was::Doer("anything", "uses")), ("uses", Was::Done("symbols", "uses")),
                ("importers|dependents", Was::Doer("files", "imports")), ("imports|dependencies", Was::Done("files", "imports")), ("implementations|implementers|subtypes", Was::Doer("types", "implements")), ("supertypes|interfaces", Was::Done("types", "implements")),
                ("called by", Was::Passive("calls")), ("used by|referenced by", Was::Passive("uses")), ("imported by", Was::Passive("imports")), ("implemented by|extended by", Was::Passive("implements")),
                ("reached by|reachable from", Was::Passive("calls+")), ("reaches|reach|reaching", Was::Active("calls+")), ("calling", Was::Active("calls")), ("using", Was::Active("uses")), ("importing|depends on|depend on", Was::Active("imports")), ("implementing|extending", Was::Active("implements")),
            ],
            ..Default::default()
        }
    }
    fn relations<'a>(&self, s: &'a Setting<'a>, db: &mut Database<'a>) {
        let g = &s.graph;
        // The function that this node is, or is in.
        let who = move |j: usize| -> Option<u32> { let n = &g.at(j); if callable(n) || n.kind == NodeKind::File { Some(j as u32) } else { s.around.of(&n.path(), Span { start: n.start, end: n.end }) } };
        let calls = move |pick: fn(&Node<'_>) -> bool, all: bool| -> Draft {
            // Whoever hands a function over as a value may be why it runs.
            Draft::guessed((0..g.len()).into_par_iter().filter(|i| g.is(*i) && pick(&g.at(*i))).flat_map_iter(|i| g.inc(i).filter(|e| e.0.detail() != "import").filter_map(move |(e, from)| {
                let sure = match e.kind { EdgeKind::Calls => e.confidence() > Confidence::Heuristic, EdgeKind::References => false, _ => return None };
                if !sure && !all { return None; }
                Some((who(from)?, i as u32, sure))
            })).collect::<Vec<_>>())
        };
        let or_lost = move |mut d: Draft, pick, kinds: &[RefKind]| { let x = s.unlinked().links(g, pick, kinds); d.join(Draft { hubs: x.names, into: x.into, out: x.out, ..Default::default() }); d };
        let who_makes = move || or_lost(calls(is_type, false), is_type, &[RefKind::Call]);
        // To make a thing is to run its constructor.
        let built = move |d: &mut Draft, only: bool| {
            let mut of: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
            for (t, n) in g.nodes() { if is_type(&n) { for (e, j) in g.out(t) { if e.kind == EdgeKind::Contains && SymbolKind::parse(g.at(j).sub()) == Some(SymbolKind::Constructor) { of.entry(t as u32).or_default().push(j as u32); } } } }
            let of = |t: u32| of.get(&t).into_iter().flatten().copied();
            let links: Vec<_> = d.links.iter().flat_map(|(a, t, sure)| of(*t).map(|c| (*a, c, *sure))).collect();
            let out: Vec<_> = d.out.iter().flat_map(|(h, t)| of(*t).map(|c| (*h, c))).collect();
            if only { (d.links, d.out) = (links, out); } else { d.links.extend(links); d.out.extend(out); }
        };
        // What may run without being named: by dynamic dispatch, as part of a
        // value that is handed on, or from outside of the project.
        let unnamed = move |d: &mut Draft, by: &(dyn Fn(usize) -> Option<u32> + Sync)| -> Result<()> {
            let v = s.cx.dispatch()?;
            let mut runs = Draft::default();
            for m in v.tops() {
                let from: Vec<u32> = g.inc(m).filter(|(e, _)| e.kind == EdgeKind::Calls).filter_map(|(_, j)| by(j)).collect();
                if from.is_empty() { continue; }
                runs.into.extend(from.into_iter().map(|a| (a, runs.hubs)));
                runs.out.extend(v.below(m).map(|o| (runs.hubs, o as u32)));
                runs.hubs += 1;
            }
            runs.links.extend(v.values().filter_map(|(f, h)| Some((by(h)?, f as u32, false))));
            runs.links.extend(s.unlinked().open(g, s.cx.files, &s.around).into_iter().map(|(t, m)| (t, m, false)));
            d.join(runs);
            Ok(())
        };
        let who_calls = move || -> Result<Draft> { let mut made = who_makes(); built(&mut made, true); let mut d = or_lost(calls(callable, true), callable, &[RefKind::Call, RefKind::Read]); d.join(made); unnamed(&mut d, &who)?; Ok(d) };
        let who_uses = move || -> Result<Draft> {
            let mut d = or_lost(Draft::guessed((0..g.len()).into_par_iter().filter(|i| g.is(*i) && g.at(*i).kind == NodeKind::Symbol).flat_map_iter(|i| g.inc(i).filter(|(e, _)| e.kind.is_use() && e.detail() != "import").filter_map(move |(e, j)| {
                Some((if g.at(j).kind == NodeKind::Symbol { j as u32 } else { who(j)? }, i as u32, e.confidence() > Confidence::Heuristic))
            })).collect::<Vec<_>>()), |n| n.kind == NodeKind::Symbol, &[]);
            built(&mut d, false);
            unnamed(&mut d, &|j| if g.at(j).kind == NodeKind::Symbol { Some(j as u32) } else { who(j) })?;
            // What only names itself is not used.
            d.apart = true;
            Ok(d)
        };
        // What another file offers on; that alone does not use it.
        db.add(Told::new("reexported", &["symbol", "yes"], g.len(), move |i, _, take| {
            if !g.is(i as usize) || g.at(i as usize).kind != NodeKind::Symbol { return None; }
            take(&[Val::Id(i), yes(g.inc(i as usize).any(|(e, _)| e.detail() == "import" && s.around.file(e.path()).is_some_and(|f| s.unlinked().passes_on(f, &e))))]);
            Some(())
        }));
        db.add(Linked::new("calls", ["caller", "function"], who_calls).kept(s));
        db.add(Linked::new("makes", ["caller", "type"], move || Ok(who_makes())).kept(s));
        db.add(Linked::new("uses", ["user", "used"], who_uses).kept(s));
        // The same for all code in a file.
        let by_file = move |mut d: Draft| -> Draft {
            let file = |i: u32| s.around.file(g.at(i as usize).path());
            if d.apart {
                // A use of itself is none of the file either.
                d.links.retain(|l| l.0 != l.1);
                let (own, mut of): (FxHashSet<(u32, u32)>, FxHashMap<(u32, u32), (u32, bool)>) = (d.out.iter().copied().collect(), Default::default());
                for (a, h) in &d.into { if let Some(f) = file(*a) { of.entry((f, *h)).and_modify(|x| x.1 |= x.0 != *a).or_insert((*a, false)); } }
                // Another hub may still lead from the file to it.
                let mut leads: FxHashMap<(u32, u32), bool> = FxHashMap::default();
                for ((f, h), (a, more)) in &of { if own.contains(&(*h, *a)) { *leads.entry((*f, *a)).or_default() |= *more; } }
                let alone: Vec<(u32, u32)> = leads.into_iter().filter(|x| !x.1).map(|x| x.0).collect();
                if !alone.is_empty() {
                    let mut hubs: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
                    let asked: FxHashSet<u32> = alone.iter().map(|x| x.1).collect();
                    for (h, t) in &d.out { if asked.contains(t) { hubs.entry(*t).or_default().push(*h); } }
                    d.except.extend(alone.into_iter().filter(|(f, a)| hubs[a].iter().all(|h| of.get(&(*f, *h)).is_none_or(|x| x == &(*a, false)))));
                }
                d.apart = false;
            }
            d.links = d.links.into_iter().filter_map(|(a, b, sure)| Some((file(a)?, b, sure))).collect();
            d.into = d.into.into_iter().filter_map(|(a, h)| Some((file(a)?, h))).collect();
            d
        };
        db.add(Linked::new("filecalls", ["file", "function"], move || Ok(by_file(who_calls()?))).kept(s));
        db.add(Linked::new("filemakes", ["file", "type"], move || Ok(by_file(who_makes()))).kept(s));
        db.add(Linked::new("fileuses", ["file", "used"], move || Ok(by_file(who_uses()?))).kept(s));
        // Functions of a type.
        let around = &s.around;
        db.add(Linked::new("holder", ["function", "type"], move || Ok(Draft::guessed((0..g.len()).into_par_iter().filter(|i| g.is(*i) && callable(&g.at(*i))).flat_map_iter(|i| {
            let n = g.at(i);
            around.all(n.path(), Span { start: n.start, end: n.end }, false).into_iter().filter(|t| is_type(&g.at(*t as usize))).map(move |t| (i as u32, t, true))
        }).collect::<Vec<_>>()))));
        db.add(Linked::new("indirs", ["function", "directory"], move || Ok(Draft::certain(g.nodes().filter(|(_, n)| callable(n) || n.kind == NodeKind::File).flat_map(|(i, n)| above(n.path()).map(move |d| (i as u32, directory(s, d))))))));
        let imports = move || g.files().flat_map(|(i, _)| g.out(i).filter(|(e, j)| e.kind == EdgeKind::Imports && g.at(*j).kind == NodeKind::File).map(move |(_, j)| (i, j)));
        // Where the files of a directory are one package, it is imported whole.
        db.add(Linked::new("imports", ["file", "imported"], move || {
            let place = |i: usize| (g.at(i).lang(), above(g.at(i).path()).next());
            let mut mates: FxHashMap<_, Vec<u32>> = FxHashMap::default();
            for (i, _) in g.files().filter(|(_, n)| s.cx.files.semantics(n.lang()).shared && !s.cx.tests.file(n.path())) { mates.entry(place(i)).or_default().push(i as u32); }
            let mut all: FxHashSet<(u32, u32)> = FxHashSet::default();
            for (i, j) in imports() { all.insert((i as u32, j as u32)); if place(i) != place(j) { all.extend(mates.get(&place(j)).into_iter().flatten().map(|k| (i as u32, *k))); } }
            Ok(Draft::certain(all))
        }));
        // A directory imports another if a file in it does, unless one of
        // them holds the other file as well.
        db.add(Linked::new("dirimports", ["directory", "imported"], move || {
            let mut all: FxHashSet<(&str, &str)> = FxHashSet::default();
            for (i, j) in imports() {
                let (a, b) = (g.at(i).path(), g.at(j).path());
                let (up, down): (Vec<&str>, Vec<&str>) = (above(a).collect(), above(b).collect());
                for x in up.iter().filter(|x| !down.contains(x)) { for y in down.iter().filter(|y| !up.contains(y)) { all.insert((x, y)); } }
                if up[0] != down[0] { all.insert((up[0], down[0])); }
            }
            Ok(Draft::certain(all.into_iter().map(|(a, b)| (directory(s, a), directory(s, b)))))
        }));
        db.add(Linked::new("someimports", ["one", "imported"], move || Ok(Draft::certain(imports().flat_map(|(i, j)| {
            let (a, b) = (g.at(i).path(), g.at(j).path());
            let there = above(b).filter(|d| !above(a).any(|x| x == *d)).map(|d| (i as u32, directory(s, d))).collect::<Vec<_>>();
            there.into_iter().chain(above(a).filter(|d| !above(b).any(|x| x == *d)).map(|d| (directory(s, d), j as u32)).collect::<Vec<_>>())
        })))));
        db.add(Linked::new("supertypes", ["type", "supertype"], move || {
            let d = s.cx.dispatch()?;
            if let Some(i) = d.open().first() {
                let (n, k) = (g.at(*i as usize), d.open().len());
                s.note(format!("{k} {} something from outside the project, such as `{}` in {}. Which methods {} from there is not known, so an `implements` that rests on them is missing here.", if k == 1 { "type embeds" } else { "types embed" }, n.name(), n.path(), if k == 1 { "it has" } else { "they have" }));
            }
            Ok(Draft::guessed(g.nodes().filter(|(_, n)| is_type(n) || n.sub() == "impl").flat_map(|(i, n)| {
            // An `impl` block speaks for the type it is of.
            let me: Vec<usize> = if n.sub() == "impl" { g.out(i).filter(|(e, j)| e.kind.is_use() && is_type(&g.at(*j)) && g.at(*j).name() == n.name()).map(|x| x.1).collect() } else { vec![i] };
            g.out(i).filter(|(e, j)| matches!(e.kind, EdgeKind::Extends | EdgeKind::Implements) && is_type(&g.at(*j))).flat_map(|(e, j)| me.iter().filter(|m| **m != j).map(|m| (*m as u32, j as u32, e.confidence() > Confidence::Heuristic)).collect::<Vec<_>>()).collect::<Vec<_>>()
        }).chain(d.fits().map(|(t, i, sure)| (t as u32, i as u32, sure)))))
        }));
    }
}
