//! The grammar and its messages, without a project.

use aperture_query::ask::{page, read};
use aperture_query::syntax::{parse, understand};
use aperture_lib::query_words as suppliers;
use aperture_query::vocabulary::words;
use aperture_query::words::Words;

fn all() -> Words { words(&suppliers()) }
const NOW: i64 = 1_780_000_000;
fn queries() -> Vec<String> {
    include_str!("trial.txt").split("\n@ ").skip(1).map(|t| t.lines().skip(1).filter(|l| !l.starts_with(['>', '?', '!'])).collect::<Vec<_>>().join("\n")).collect()
}
#[track_caller]
fn round(q: &str, w: &Words) {
    let one = parse(q, w).unwrap_or_else(|e| panic!("{q}\n{}", e[0].show(q)));
    let text = one.to_string();
    let two = parse(&text, w).unwrap_or_else(|e| panic!("{q}\nis written as\n{text}\n{}", e[0].show(&text)));
    assert_eq!(one, two, "{q}\nis written as\n{text}");
    assert_eq!(text, two.to_string());
}
#[test]
fn what_is_written_back_means_the_same() {
    let w = all();
    for q in queries() { round(&q, &w); }
    for q in ["find ``` a ``b`` ``` x", "find (functions f where not (f.exported or f in \"a b\\\"c\")) g where g.name = \"it's\"", "find functions f where \"90 days ago\" < f.date -- no\n and f.lines > -1", "find $A of ``f(`$A`)`` x",
        "find commits c where c.date > \"3 weeks ago\"\nat \"2 months ago\"", "find functions f new since \"a b\"", "find functions f where f.complexity at HEAD~2 > 5 and f changed since origin/main",
        "find functions f, g, types t where nothing calls+ f and f calls nothing and g != f and (functions h where h calls t) uses f and t.signature changed since main sort by f.lines asc, count(anything g2 where g2 uses f)"] {
        let (x, _) = understand(q, &w).unwrap_or_else(|e| panic!("{q}\n{}", e[0].show(q)));
        round(&x.to_string(), &w);
    }
}
/// What was, or could be, said in another way is refused, with the one way to
/// say it.
#[test]
fn there_is_one_way_to_say_it() {
    let w = all();
    for (q, want) in [
        ("find functions in \"src\"", "find functions f\nwhere f in \"src\""),
        ("find function where 5 < it.lines && 1", ""),
        ("find type where fix limit 3", "find types t\nwhere t.is_fix\nlimit 3"),
        ("sort by lines desc, name asc find functions f show f, file of f order by x", ""),
        ("find functions f\nshow f, file of f\norder by lines desc, name asc", "find functions f\nsort by f.lines, f.name asc\nshow f, f.file"),
        ("find functions f sort by f.lines up", "find functions f\nsort by f.lines asc"),
        ("find (callers of (\"a\")) and tests where it.file = \"x\"", "find anything g\nwhere g calls \"a\"\n  and g in tests\n  and g.file = \"x\""),
        ("find callers of \"a\" except callers of \"b\"", "find anything g\nwhere g calls \"a\"\n  and not g calls \"b\""),
        ("find functions where not name like \"a*\" and (exported or (test and lines>=3))", "find functions f\nwhere not f.name like \"a*\"\n  and (f.exported or (f.is_test and f.lines >= 3))"),
        ("find flow from `a` to `b` except through `c`", "find data path from `a` to `b` avoiding `c`"),
        ("find functions f where f.callers.lines > 3", "find functions f\nwhere (anything g where g calls f).lines > 3"),
        ("find functions f where f called by \"a\" or f is reached by tests", "find functions f\nwhere \"a\" calls f\n  or tests calls+ f"),
        ("find functions f where f not in \"src\" and f is not exported", "find functions f\nwhere not f in \"src\"\n  and not f.exported"),
        ("find functions f where not anything calls f and f.exported = true", "find functions f\nwhere nothing calls f\n  and f.exported"),
        ("find functions f, functions g where f calls g", "find functions f, g\nwhere f calls g"),
        ("find commits c where c.date > 2026-01-02 and c.date < 3 weeks ago", "find commits c\nwhere c.date > \"2026-01-02\"\n  and c.date < \"3 weeks ago\""),
        ("find functions f where changed since main and f.path in \"src/a\"", "find functions f\nwhere f changed since \"main\"\n  and f in \"src/a\""),
    ] {
        match understand(q, &w) {
            Ok((x, old)) => {
                let text = x.to_string();
                assert_eq!(text, want, "{q}");
                // Two ways that mean the same are left as they are.
                assert_eq!(old.is_empty(), parse(q, &w).is_ok());
                assert!(!old.is_empty() || q.contains("not anything") || q.contains(", functions g"), "{q}");
                round(&text, &w);
            }
            Err(e) => assert!(want.is_empty(), "{q}\n{}", e[0].show(q)),
        }
    }
}
/// Messages as people see them; many of the queries are what agents wrote. Look at each change here with care; set
/// `BLESS` to write them anew.
#[test]
fn mistakes_lead_to_what_was_meant() {
    let w = all();
    let old = include_str!("mistakes.txt");
    let new: Vec<String> = old.split("\n\n\n").filter(|t| !t.trim().is_empty()).map(|t| {
        let q = t.trim_matches('\n').split("\n---\n").next().unwrap();
        let e = read(q, &w, NOW).err().unwrap_or_else(|| panic!("this is accepted:\n{q}")).to_string();
        // The explanations have a test of their own.
        let (say, rest) = e.split_once("\n\nAbout ").unwrap_or((&e, ""));
        let e = format!("{say}{}", rest.find("\n\nIf this is what you mean").map_or("", |i| &rest[i..]));
        // Whoever takes our advice must not be refused again.
        if let Some((_, t)) = e.split_once("\ntry:\n") { read(t, &w, NOW).unwrap_or_else(|e| panic!("{q}\nleads to\n{e}")); }
        format!("{q}\n---\n{}", e.split_once("\n\n").map_or(&e[..], |x| x.1))
    }).collect();
    let new = new.join("\n\n\n") + "\n";
    if std::env::var_os("BLESS").is_some() { std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/mistakes.txt"), &new).unwrap(); return; }
    for (a, b) in old.trim_end().split("\n\n\n").zip(new.trim_end().split("\n\n\n")) { assert_eq!(a, b, "\nwanted\n{a}\ngot\n{b}"); }
}
#[test]
fn the_page_shows_only_what_works() {
    let w = all();
    let p = page(&w);
    let examples: Vec<String> = p.split("## Examples").nth(1).unwrap().split("\n\n").filter(|b| b.starts_with("    ")).map(|b| b.lines().map(|l| &l[4..]).collect::<Vec<_>>().join("\n")).collect();
    assert_eq!(examples.len(), 7);
    for q in examples { read(&q, &w, NOW).unwrap_or_else(|e| panic!("{q}\n{e}")); }
    for word in w.all() { assert!(p.contains(&format!("`{word}`")), "{word}"); }
}
/// Every topic is explained, all that begins a clause or a condition is in one,
/// and the marks that name the topics are not shown.
#[test]
fn the_page_is_explained_by_topic() {
    use aperture_query::topics::{about, names, search};
    let (w, page) = (all(), page(&all()));
    assert!(!page.contains("<!--"));
    let raw = include_str!("../src/language.md");
    let mut said = String::new();
    for t in names() {
        let s = search(t, 1, raw, &w).pop().unwrap_or_else(|| panic!("nothing about {t}"));
        assert!(s.starts_with(&format!("About {t}:\n")) && s.lines().count() > 1 && !s.contains("<!--"), "{t}: {s}");
        said += &s;
    }
    for s in ["define ", "where ", "group by ", "having ", "sort by ", "limit ", "show ", "changed since", "added since", "new since", "gone since", "nothing calls", "calls+", "call path from", "data path from", "execution path from", "avoiding", "`entry`", "`exit`", "like ", "count(SET)", "$X of"] { assert!(said.contains(s), "no topic explains {s}"); }
    // A mistake gets the part that it is in, and what such a thing has.
    for (q, topic, has) in [("find commits c where c is large", "properties", "`message`"), ("find functions f where f.lines > 50 and f.complexity is high", "properties", "`complexity`"), ("find functions f where f calls+ `lock($$$)` x", "code", "in a condition"), ("find data path from `a` x to `b`", "data paths", "avoiding"),
        ("find functions f where count(x) > 3", "counts", "count(SET)"), ("find functions f where f.name in [\"a\", \"b\"]", "properties", "One of several"), ("find widgets w", "sets", "`functions`"), ("find functions f where f changed since", "versions and dates", "REV")] {
        let e = understand(q, &w).unwrap_err();
        let s = about(&e[0], q, raw, &w);
        assert!(s.starts_with(&format!("About {topic}:")) && s.contains(has), "{q}\n{s}");
    }
}
/// Another name for a word is refused with the right one as advice, never
/// quietly taken: there is one way to say each thing.
#[test]
fn other_names_are_only_advice() {
    let w = all();
    let mut tried = 0;
    let mut refused = |q: String, right: &str| {
        let e = read(&q, &w, NOW).err().unwrap_or_else(|| panic!("this is accepted:\n{q}")).to_string();
        assert!(e.contains(&format!("`{right}`")), "{q}\n{e}");
        tried += 1;
    };
    // A word may be another name in one place and the right one in another.
    let names = |word: &'static str, right: &[&str]| -> Vec<&'static str> { word.split('|').skip(1).filter(|n| !right.contains(n)).collect() };
    let first = |v: Vec<&'static str>| -> Vec<&'static str> { v.into_iter().map(|x| x.split('|').next().unwrap()).collect() };
    let (kinds, props, verbs) = (first(w.kinds.iter().map(|k| k.word).collect()), first(w.props.iter().map(|p| p.word).collect()), first(w.verbs.iter().map(|v| v.word).collect()));
    for k in &w.kinds { for n in names(k.word, &kinds) { refused(format!("find {n} x"), k.word.split('|').next().unwrap()); } }
    for p in &w.props { for n in names(p.word, &props) { refused(format!("find anything x show x.{n}"), p.word.split('|').next().unwrap()); } }
    for v in &w.verbs { for n in names(v.word, &verbs) { refused(format!("find anything x, anything y where x {n} y"), v.word.split('|').next().unwrap()); } }
    assert!(tried > 20, "{tried}");
    // Nor are they shown to anyone: not on the page, not for a slip of the pen.
    let right = |n: &str| [&kinds, &props, &verbs].iter().any(|v| v.contains(&n));
    // `find call path` is a form of its own.
    let page = page(&w).replace("find call path", "");
    let say = |word: &'static str, q: &dyn Fn(&str) -> String| for n in word.split('|').skip(1).filter(|n| !right(n)) {
        for form in [format!("`{n}`"), format!(".{n} "), format!(".{n}`"), format!("find {n} ")] { assert!(!page.contains(&form), "the page shows {form}"); }
        let slip = format!("{}{}", &n[..2], &n[3..]);
        let Err(e) = read(&q(&slip), &w, NOW) else { continue };
        let e = e.to_string();
        assert!(!e.split(|c: char| !c.is_alphanumeric() && c != '_').any(|x| x == n), "{n} is shown:\n{e}");
    };
    for k in &w.kinds { say(k.word, &|n| format!("find {n} x")); }
    for p in &w.props { say(p.word, &|n| format!("find anything x show x.{n}")); say(p.word, &|n| format!("find anything x where x.{n} = 1")); }
    for v in &w.verbs { say(v.word, &|n| format!("find anything x, anything y where x {n} y")); }
}
/// Words, signs and nonsense in any order: never a crash, and whatever is
/// accepted can be written back.
#[test]
fn nonsense_is_refused_politely() {
    let w = all();
    let mut pool: Vec<String> = "define find where group by having sort order limit show at new gone since and or except not of in inside has some no every all count ( ) ( ) ( ) , . = != < > >= like \"a*\" \"src/x.ts\" 'q' `f($X)` $X `` ` \" $ 3 -1 2026-01-02 90 days ago it f g x = main v1.0 HEAD~2 path call data execution from to avoiding through entry exit sum( max( count( é 🦀 # -- \n true anything nothing calls+ + asc desc with".split(' ').map(str::to_string).collect();
    pool.extend(w.all().into_iter().map(str::to_string));
    pool.push("\n".into());
    let mut texts = queries();
    texts.extend(include_str!("old.txt").split("\n@ ").skip(1).map(|t| t.split_once('\n').unwrap().1.to_string()));
    let (w, pool, texts) = (&w, &pool, &texts);
    let some = move |part: u64| {
        let mut x = 88_172_645_463_325_252u64.wrapping_mul(2 * part + 1);
        let mut pick = |n: usize| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (x % n as u64) as usize };
        let mut fine = 0;
        for round_no in 0..50_000 {
            let q = if round_no % 2 == 0 {
                (0..1 + pick(12)).map(|_| pool[pick(pool.len())].clone()).collect::<Vec<_>>().join(" ")
            } else {
                // A real query with a few words changed, dropped or doubled.
                let mut t: Vec<String> = texts[pick(texts.len())].split(' ').map(str::to_string).collect();
                for _ in 0..1 + pick(3) { if t.is_empty() { break; } let i = pick(t.len()); match pick(4) { 0 => { t.remove(i); } 1 => { let d = t[i].clone(); t.insert(i, d); } 2 => t[i] = pool[pick(pool.len())].clone(), _ => { let s: String = t[i].chars().skip(1).collect(); t[i] = s; } } }
                t.join(" ")
            };
            match understand(&q, w) { Ok((x, _)) => { fine += 1; let t = x.to_string(); let two = parse(&t, w).unwrap_or_else(|e| panic!("{q}\nis written as\n{t}\n{}", e[0].show(&t))); assert_eq!(x, two, "{q}\nis written as\n{t}"); let _ = read(&q, w, NOW); } Err(e) => { assert!(!e.is_empty()); for p in e { p.show(&q); } } }
        }
        fine
    };
    let fine: i32 = std::thread::scope(|s| (0..8).map(|n| s.spawn(move || some(n))).collect::<Vec<_>>().into_iter().map(|t| t.join().unwrap()).sum());
    println!("{fine} were queries");
    assert!(fine > 5_000, "{fine}");
    for deep in ["(".repeat(50_000), "not ".repeat(50_000), "callers of ".repeat(50_000)] { for q in [format!("find {deep}"), format!("find functions where {deep}")] { assert!(parse(&q, w).is_err()); } }
}
