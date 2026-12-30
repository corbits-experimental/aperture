//! Code that looks like an example, and the plain parts of any language:
//! loops, branches, calls, parameters.

use super::*;
use super::live::Linked;
use crate::net::Draft;
use crate::plan::{Set, Source, Test};
use crate::words::*;
use aperture_module_api::tree_sitter::Node;
use aperture_syntax_kit::pattern::{Match, Pattern, Query};
use rayon::prelude::*;
use std::collections::BTreeMap;

const PLACE: &[Type] = &["code", "loop", "branch", "try", "call", "parameter"];
pub struct Syntax;
impl Supplier for Syntax {
    fn words(&self) -> Words {
        let kind = |word: &'static str, gives: Type| Kind { word, gives, set: Set::from("syntax", vec![(0, Test::Is(Val::text(gives)))], 1) };
        let prop = |word, sort, col| Prop { word, of: PLACE, sort, from: Source::new("place", col), old: None };
        Words {
            kinds: vec![kind("loops", "loop"), kind("branches", "branch"), kind("tries", "try"), kind("calls", "call"), kind("parameters", "parameter")],
            props: vec![prop("text", Sort::Text, 1), prop("path", Sort::Path, 2), prop("file", Sort::Path, 2), prop("directory", Sort::Path, 3), prop("language", Sort::Text, 4), prop("line", Sort::Number, 5), prop("lines", Sort::Number, 6), prop("is_test|test", Sort::YesNo, 7),
                Prop { word: "name", of: &["call", "parameter"], sort: Sort::Text, from: Source::new("place", 8), old: None }, prop("function", Sort::Text, 9)],
            was: vec![("parameters", Was::Inner("parameters")), ("calls", Was::Doer("calls", "calls")), ("loops", Was::Inner("loops")), ("branches", Was::Inner("branches")), ("tries", Was::Inner("tries"))],
            verbs: vec![Verb { back: true, ..Verb::new("calls|call", &["call"], &["function"], "sites") }, Verb::new("calls|call", &["code"], &["function"], "target")],
            // A part of some code can name a function, or be one.
            holds: vec![Holds { of: "part", gives: "function", rel: "denotes" }],
            within: vec![Within { nests: true, of: PLACE, gives: &["function", "type", "file", "directory", "code", "loop", "branch", "try", "call"], rel: "inside" }, Within { nests: true, of: &["function", "type", "symbol", "comment"], gives: PLACE, rel: "inside" }],
            later: vec![("execution", "Aperture does not yet follow the order of steps inside functions"), ("data", "Aperture does not yet follow values from place to place")],
            ..Default::default()
        }
    }
    fn relations<'a>(&self, s: &'a Setting<'a>, db: &mut Database<'a>) {
        let g = &s.graph;
        let found = move |sort: Type, v: Vec<(u32, String, Vec<Span>)>| -> Vec<Vec<u32>> { v.into_iter().map(|(f, src, spans)| s.places(sort, f, &src, &spans)).collect() };
        db.add(Asked::new("code", &["pattern", "place"], move |p| Ok(found("code", matches(s, p)?.into_iter().map(|(f, src, m)| (f, src, m.into_iter().map(|m| m.span).collect())).collect()).into_iter().flatten().map(|i| (vec![Val::Id(i)], true)).collect())));
        db.add(Asked::new("part", &["pattern", "hole", "place"], move |p| {
            let mut by: BTreeMap<String, Vec<(u32, String, Vec<Span>)>> = BTreeMap::new();
            for (f, src, m) in matches(s, p)? { let mut one: BTreeMap<String, Vec<Span>> = BTreeMap::new(); for m in m { for (h, x) in m.bindings { one.entry(h).or_default().push(x); } } for (h, x) in one { by.entry(h).or_default().push((f, src.clone(), x)); } }
            Ok(by.into_iter().flat_map(|(h, v)| found("code", v).into_iter().flatten().map(move |i| (vec![Val::text(&h), Val::Id(i)], true)).collect::<Vec<_>>()).collect())
        }));
        // What each `$X` of a match is: of the match as a whole (`of` is empty),
        // or of the one in which `$of` is at this place.
        db.add(Asked::new("held", &["pattern", "of", "hole", "place", "text"], move |p| {
            let mut out: Facts = vec![];
            for (f, src, m) in matches(s, p)? {
                let whole = s.places("code", f, &src, &m.iter().map(|m| m.span).collect::<Vec<_>>());
                // All at once: each call of `places` counts the lines of the file.
                let mut parts = s.places("code", f, &src, &m.iter().flat_map(|m| m.bindings.iter().map(|b| b.1)).collect::<Vec<_>>()).into_iter();
                for (m, i) in m.iter().zip(whole) {
                    let parts: Vec<u32> = parts.by_ref().take(m.bindings.len()).collect();
                    for (h, x) in &m.bindings {
                        let t = Val::text(&same(src.get(x.start as usize..x.end as usize).unwrap_or("")));
                        let mut say = |of: &str, i: u32| out.push((vec![Val::text(of), Val::text(h), Val::Id(i), t.clone()], true));
                        say("", i);
                        for ((of, _), j) in m.bindings.iter().zip(&parts) { say(of, *j); }
                    }
                }
            }
            Ok(out)
        }));
        db.add(Asked::new("syntax", &["kind", "place"], move |k| {
            let sort = *["loop", "branch", "try", "call", "parameter"].iter().find(|x| **x == k).ok_or_else(|| Error::invalid(format!("no syntax is called `{k}`")))?;
            Ok(found(sort, syntax(s, sort)?).into_iter().flatten().map(|i| (vec![Val::Id(i)], true)).collect())
        }));
        db.add(About::new("place", &["place", "text", "path", "directory", "language", "line", "lines", "test", "name", "function"], move |i| {
            let Some((m, (f, span, line))) = s.made(i).and_then(|m| m.at.map(|a| (m, a))) else { return Ok(vec![]) };
            let n = &g.at(f as usize);
            let src = s.source(f).unwrap_or_else(|| "".into());
            let text = src.get(span.start as usize..span.end as usize).unwrap_or(&m.label);
            // Code outside any function has none, only its file.
            let around = s.around.of(&n.path(), span).map(|f| g.at(f as usize)).filter(|f| callable(f));
            // What is called stands before the arguments, a parameter's name
            // before its type.
            let head = text.split(if m.sort == "call" { ['(', '<', '!', '{'] } else { [':', '=', ' ', '?'] }).next().unwrap_or(text).trim_start_matches("new ").trim();
            let name = head.rsplit(['.', ':', ' ']).next().unwrap_or(head);
            Ok(vec![(vec![Val::text(text), Val::text(&n.path()), Val::text(above(&n.path()).next().unwrap_or(".")), Val::text(&n.lang()), Val::Int(line as i64), Val::Int(text.lines().count() as i64), yes(s.cx.tests.file(&n.path()) || around.is_some_and(|f| s.cx.tests.symbol(&f))), Val::text(name), Val::text(around.map_or("", |f| if f.qname().is_empty() { &f.name() } else { &f.qname() }))], true)])
        }));
        // The smallest call that a use stands in.
        db.add(Linked::new("sites", ["function", "call"], move || {
            let v = s.cx.dispatch()?;
            // By file: where a use begins and ends, what it leads to, and for
            // one that was not linked the hub of all that it may mean.
            let mut edges: FxHashMap<u32, Vec<(u32, u32, u32, Option<bool>)>> = FxHashMap::default();
            let (lost, out) = s.unlinked().places(g, |n| callable(n), &[RefKind::Call]);
            let mut d = Draft { hubs: out.iter().map(|x| x.0 + 1).max().unwrap_or(0), into: out.into_iter().map(|(hub, f)| (f, hub)).collect(), ..Default::default() };
            let meant: rustc_hash::FxHashSet<u32> = d.into.iter().map(|x| x.1).collect();
            for (from, at, hub) in lost.into_iter().filter(|x| meant.contains(&x.2)) { if let Some(f) = s.around.file(g.at(from as usize).path()) { edges.entry(f).or_default().push((at, at + 1, hub, None)); } }
            for (i, _) in g.nodes().filter(|(_, n)| callable(n)) {
                let direct = g.inc(i).map(|(e, _)| { let sure = e.confidence() > Confidence::Heuristic; (e, sure) });
                for (e, sure) in direct.chain(v.above(i).flat_map(|m| g.inc(m)).map(|(e, _)| (e, false))) { if e.kind == EdgeKind::Calls && let Some(f) = s.around.file(&e.path()) { edges.entry(f).or_default().push((e.start, e.end, i as u32, Some(sure))); } }
            }
            for (f, src, calls) in syntax(s, "call")? {
                let (mut x, mut to) = (vec![], vec![]);
                for (start, end, i, sure) in edges.get(&f).into_iter().flatten() { if let Some(c) = calls.iter().filter(|c| c.start <= *start && *end <= c.end).min_by_key(|c| c.end - c.start) { x.push(*c); to.push((*i, *sure)); } }
                for (p, (i, sure)) in s.places("call", f, &src, &x).into_iter().zip(to) { match sure { Some(sure) => d.links.push((i, p, sure)), None => d.out.push((i, p)) } }
            }
            Ok(d)
        }));
        db.add(About::new("target", &["place", "function"], move |i| Ok(aims(s, i, true))));
        db.add(About::new("denotes", &["place", "function"], move |i| Ok(aims(s, i, false))));
        // What functions do, without how it is laid out or explained.
        db.add(Listed::new("bodies", &["function", "body"], move || {
            let files: Vec<(&str, Vec<(u32, u32, u32)>)> = g.files().map(|(f, n)| (n.path(), s.nodes_in(f as u32).map(|i| (i, g.at(i as usize))).filter(|x| callable(&x.1)).map(|(i, n)| (i, n.start, n.end)).collect())).filter(|x: &(&str, Vec<_>)| !x.1.is_empty()).collect();
            let view = s.cx.files;
            let step = s.cx.progress.step("read functions", files.len());
            let out = files.par_iter().flat_map_iter(|(p, of)| {
                if !step.next() { return vec![]; }
                let Some(src) = view.source(p) else { return vec![] };
                let Some(t) = view.parse(p, &src) else { return vec![] };
                let mut out = vec![];
                for (i, from, to) in of {
                    let (from, to) = (*from as usize, *to as usize);
                    let mut body = None;
                    if let Some(x) = t.root_node().descendant_for_byte_range(from, to) { walk(x, &mut |x| if body.is_none() && x.start_byte() >= from && x.end_byte() <= to { body = x.child_by_field_name("body"); }); }
                    if let Some(b) = body { out.push((vec![Val::Id(*i), Val::text(&plain(b, &src))], true)); }
                }
                out
            }).collect();
            s.cx.progress.check()?;
            Ok(out)
        }));
    }
}
/// What a call, or the last name in a piece of code, leads to.
fn aims(s: &Setting, i: u32, call: bool) -> Facts {
    let g = &s.graph;
    let Some((f, span)) = s.at(i) else { return vec![] };
    let path = &g.at(f as usize).path();
    let Some(src) = s.source(f) else { return vec![] };
    let text = src.get(span.start as usize..span.end as usize).unwrap_or("");
    // Where the name of what is called ends, or where the name itself does.
    let end = if call { span.start as usize + callee_end(text) } else { span.end as usize };
    let mut out: Facts = vec![];
    if !call {
        // A function written in place, or its definition.
        if let Some(n) = s.nodes_in(f).find(|n| { let n = &g.at(*n as usize); callable(n) && n.start == span.start && n.end == span.end }) { return vec![(vec![Val::Id(n)], true)]; }
        if text.contains("=>") || text.starts_with("function") || text.starts_with("async") || text.starts_with('|') || text.starts_with("func") || text.starts_with("lambda") {
            // It has no name, so its code counts as the function's around it.
            return s.around.of(path, span).map(|f| (vec![Val::Id(f)], false)).into_iter().collect();
        }
    }
    let here = s.uses_ending(f, end as u32);
    for e in here.iter().filter(|e| e.kind.is_use() && e.start >= span.start) {
        let Some(t) = g.idx(e.dst()) else { continue };
        if callable(&g.at(t)) { out.push((vec![id(t)], e.confidence() > Confidence::Heuristic)); }
        if e.kind == EdgeKind::Calls && let Ok(v) = s.cx.dispatch() { out.extend(v.below(t).map(|o| (vec![id(o)], false))); }
    }
    if out.is_empty() {
        let name = src[..end].rsplit(|c: char| !c.is_alphanumeric() && c != '_' && c != '$').next().unwrap_or("");
        // An unknown function may be any of its name.
        if !name.is_empty() && here.is_empty() { out.extend(g.nodes().filter(|(_, n)| callable(n) && n.name() == name && n.lang() == g.at(f as usize).lang()).map(|(i, _)| (vec![id(i)], false))); }
    }
    out
}
/// `a.b<T>(x)(y)` calls what comes back from `a.b`; `a.b` is what it names.
fn callee_end(text: &str) -> usize { let e = text.find(['(', '<', '!', '{']).unwrap_or(text.len()); text[..e].trim_end().len() }

fn extension(p: &str) -> &str { p.rsplit_once('.').map_or("", |x| x.1) }
/// Everything that looks like the pattern, by file.
fn matches(s: &Setting, pattern: &str) -> Result<Vec<(u32, String, Vec<Match>)>> {
    let (f, around) = (s.cx.files, &s.around);
    let paths = f.paths();
    // A pattern is code of the languages in which it makes sense.
    let mut by: BTreeMap<&str, Query> = BTreeMap::new();
    let mut why: BTreeMap<&str, Error> = BTreeMap::new();
    for p in &paths { let e = extension(p); if !by.contains_key(e) && !why.contains_key(e) && f.language(p).is_some() { match Pattern::compile(pattern, f.frames(p), &|s| f.parse(p, s)) { Ok(x) => { by.insert(e, Query { find: Some(x), limits: f.limits().clone(), ..Default::default() }); } Err(x) => { why.insert(e, x); } } } }
    // A rule for style sheets says nothing in a project that has none yet.
    if by.is_empty() && let Some(l) = f.languages().into_iter().find(|l| f.extension(l).is_ok_and(|e| { let p = format!("x.{e}"); !why.contains_key(e) && Pattern::compile(pattern, f.frames(&p), &|s| f.parse(&p, s)).is_ok() })) {
        s.note(format!("`{pattern}` is valid in {l}, and there are no such files here."));
        return Ok(vec![]);
    }
    if by.is_empty() { return Err(why.into_values().next().unwrap_or_else(|| Error::invalid("no code to search"))); }
    let step = s.cx.progress.step(format!("look for `{pattern}`, by file"), paths.len());
    let mut out: Vec<_> = paths.par_iter().filter_map(|p| {
        if !step.next() { return None; }
        let q = by.get(extension(p))?;
        let src = f.source(p)?;
        if !q.words().all(|w| src.contains(w.as_str())) { return None; }
        let (kind, frames) = f.opaque(p).unwrap_or(("", &[]));
        let inner = |body: &str| frames.iter().find_map(|(a, b)| { let s = format!("{a}{body}{b}"); let t = f.parse(p, &s).filter(aperture_module_api::is_whole)?; Some((s, t, a.len())) });
        let m = q.find(&src, &f.parse(p, &src)?, kind, &inner);
        (!m.is_empty()).then(|| Some((around.file(p)?, src, m)))?
    }).collect();
    s.cx.progress.check()?;
    out.sort_by_key(|x| x.0);
    if out.is_empty() && let Some(p) = by.values().find_map(|q| q.find.as_ref()) {
        let rare = p.words.iter().max_by_key(|w| w.len());
        let mut all: Vec<String> = paths.par_iter().filter(|x| by.contains_key(extension(x))).filter_map(|x| {
            let src = f.source(x).filter(|s| p.words.iter().all(|w| s.contains(w.as_str())))?;
            Some(format!("{x}:{}", src.as_bytes()[..src.find(rare?.as_str())?].iter().filter(|b| **b == b'\n').count() + 1))
        }).collect();
        all.sort();
        s.note(format!("`{pattern}` matches nothing. {}", aperture_syntax_kit::pattern::nothing(p, all.len(), all.first().map(String::as_str))));
    }
    Ok(out)
}
fn span(n: Node) -> Span { Span { start: n.start_byte() as u32, end: n.end_byte() as u32 } }
fn walk<'t>(root: Node<'t>, each: &mut dyn FnMut(Node<'t>)) {
    let mut c = root.walk();
    loop {
        each(c.node());
        if c.goto_first_child() { continue; }
        while !c.goto_next_sibling() { if !c.goto_parent() { return; } }
    }
}
/// Every loop, branch, try, call or parameter, by file.
fn syntax(s: &Setting, sort: Type) -> Result<Vec<(u32, String, Vec<Span>)>> {
    let (f, around) = (s.cx.files, &s.around);
    let paths = f.paths();
    let step = s.cx.progress.step(format!("look for every {sort}, by file"), paths.len());
    let mut out: Vec<_> = paths.par_iter().filter_map(|p| {
        if !step.next() { return None; }
        let v = f.vocabulary(p)?;
        let src = f.source(p)?;
        if sort == "parameter" { let x: Vec<Span> = parameters(f, p, &src).into_iter().flat_map(|l| l.1).collect(); return (!x.is_empty()).then(|| Some((around.file(p)?, src, x)))?; }
        let kinds = match sort { "loop" => v.loops, "branch" => v.branches, "call" => v.calls, _ => &["try_statement"] };
        let mut spans = vec![];
        let t = f.parse(p, &src)?;
        // Of a `try` only the part that it guards.
        walk(t.root_node(), &mut |n| if n.is_named() && kinds.contains(&n.kind()) { spans.push(span(if sort == "try" { n.child_by_field_name("body").unwrap_or(n) } else { n })); });
        (!spans.is_empty()).then(|| Some((around.file(p)?, src, spans)))?
    }).collect();
    s.cx.progress.check()?;
    out.sort_by_key(|x| x.0);
    Ok(out)
}
/// Code by which two pieces are the same however they are laid out. Spaces in
/// a string count, and the sign it is quoted with does not; `'x'` alone may
/// be a character. `a!` is `a`, known not to be null.
fn same(t: &str) -> String {
    let t = t.trim_end_matches('!');
    if let Some(s) = t.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')) && s.len() > 1 && !s.contains(['"', '\'']) { return format!("\"{s}\""); }
    if t.contains(['"', '\'', '`']) { return t.into(); }
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    t.split_whitespace().fold(String::new(), |mut out, w| { if out.ends_with(word) && w.starts_with(word) { out.push(' '); } out.push_str(w); out })
}
/// The words of some code, one space apart, without comments.
fn plain(root: Node, src: &str) -> String {
    let mut out = String::new();
    let mut end = root.start_byte();
    let mut add = |s: &str| for w in s.split_whitespace() { if !out.is_empty() { out.push(' '); } out.push_str(w); };
    let mut skip = 0;
    walk(root, &mut |n| {
        if n.start_byte() < skip { return; }
        let comment = n.kind().contains("comment");
        if !comment && n.child_count() > 0 { return; }
        // Text that no part covers, such as spaces that count in a string.
        add(src.get(end..n.start_byte()).unwrap_or(""));
        if comment { skip = n.end_byte(); } else { add(src.get(n.byte_range()).unwrap_or("")); }
        end = n.end_byte();
    });
    add(src.get(end..root.end_byte()).unwrap_or(""));
    out
}
/// Every function of a file, the outer ones first, with its own parameters.
fn parameters(f: &dyn FactsView, path: &str, src: &str) -> Vec<(Span, Vec<Span>)> {
    let (Some(v), Some(t)) = (f.vocabulary(path), f.parse(path, src)) else { return vec![] };
    let mut out = vec![];
    walk(t.root_node(), &mut |n| if n.is_named() && v.functions.contains(&n.kind()) {
        let mut own = vec![];
        if let Some(l) = n.child_by_field_name("parameters") { let mut c = l.walk(); own.extend(l.named_children(&mut c).filter(|k| v.parameters.contains(&k.kind())).map(span)); }
        if let Some(l) = n.child_by_field_name("parameter") { own.push(span(l)); }
        out.push((span(n), own));
    });
    out
}
