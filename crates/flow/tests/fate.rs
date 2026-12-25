//! What becomes of each call, by language.
use aperture_flow::*;
use aperture_module_api::LanguageModule;

/// `name: awaited taken caught always` for each call.
fn of(m: &dyn LanguageModule, path: &str, src: &str) -> Vec<String> {
    let t = m.parse(path, src).unwrap();
    assert!(!t.root_node().has_error(), "{src}");
    let sure = |s| match s { Sure::Yes => '+', Sure::No => '-', Sure::Unseen => '?', Sure::Elsewhere => '>' };
    fates(src, &t, m.vocabulary()).calls.iter().map(|f| format!("{}:{}{}{}{}", f.name.text(src), if f.awaited { "a" } else { "_" }, match f.taken { Taken::Nobody => "n", Taken::Dropped => "d", Taken::Someone => "s" }, sure(f.caught), sure(f.always))).collect()
}
fn ts(src: &str) -> String { of(&aperture_lang_typescript::TypeScript, "x.ts", src).join(" ") }
fn py(src: &str) -> String { of(&aperture_lang_python::Python, "x.py", src).join(" ") }
fn rs(src: &str) -> String { of(&aperture_lang_rust::Rust, "x.rs", src).join(" ") }
fn go(src: &str) -> String { of(&aperture_lang_go::Go, "x.go", &format!("package p\n{src}")).join(" ") }

#[test]
fn waiting_and_taking() {
    assert_eq!(ts("async function f() { await a(); b(); void c(); return d(); }"), "a:an-- b:_n-- c:_d-- d:_s--");
    assert_eq!(ts("async function f() { const x = a(); const y = b(); y.z; x2 = c(); }"), "a:_n-- b:_s-- c:_n--");
    assert_eq!(ts("async function f() { await (q ? a() : b()); q && c(); if (d()) e(); g(h()); await (i() as T); }"), "a:an-- b:an-- c:_n-- d:_s-- e:_n-- g:_n-- h:_s-- i:an--");
    assert_eq!(ts("const f = () => a(); const g = () => { b() }"), "a:_s-- b:_n--");
    assert_eq!(py("async def f():\n    await a()\n    b()\n    x = c()\n    return x\n"), "a:an-- b:_n-- c:_s--");
    assert_eq!(rs("async fn f() -> u8 { a().await; b(); c().await?; d() }"), "a:an-- b:_n-- c:as-- d:_s--");
}
#[test]
fn errors_that_end_here() {
    assert_eq!(ts("function f() { try { a() } catch (e) { b() } finally { c() } }"), "a:_n+- b:_n-- c:_n-+");
    // Thrown again, or only cleaned up after.
    assert_eq!(ts("function f() { try { a() } catch (e) { b(); throw e } try { c() } finally {} }"), "a:_n-- b:_n-- c:_n--");
    assert_eq!(ts("function f() { try { try { a() } catch (e) { throw e } } catch {} }"), "a:_n+-");
    assert_eq!(ts("function f() { a().catch(h); b().then(g, h); c().then(g).catch(h); d().then(g); e().finally(g); }").split(' ').filter(|x| x.contains(":_s")).collect::<Vec<_>>(), ["a:_s+-", "b:_s+-", "then:_s+-", "c:_s+-", "d:_s--", "e:_s--"]);
    assert_eq!(py("def f():\n    try:\n        a()\n    except E:\n        pass\n    else:\n        b()\n    with s():\n        c()\n"), "a:_n+- b:_n-- s:_s-- c:_n?-");
}
#[test]
fn functions_given_away() {
    assert_eq!(ts("function f() { try { xs.map(x => a(x)); (() => b())(); } catch {} }"), "map:_n+- a:_s>> () => b():_n+- b:_s+-");
}
#[test]
fn on_every_way_out() {
    assert_eq!(ts("function f() { p.finally(() => a()); }"), "finally:_n-- a:_s>+");
    assert_eq!(go("func f() { defer a(); defer func() { b() }(); c() }"), "a:_n-+ func() { b() }:_n-+ b:_n-+ c:_n--");
}
#[test]
fn guards() {
    let src = "function f() { if (x) return; a(); if (y) { b(); throw z } if (q) c(); if (r) return; else d(); }";
    let m = aperture_lang_typescript::TypeScript;
    let v: Vec<_> = fates(src, &m.parse("x.ts", src).unwrap(), m.vocabulary()).guards.iter().map(|g| (g.test.text(src), g.before.text(src).trim().chars().take(5).collect::<String>())).collect();
    assert_eq!(v, [("x", "a(); ".to_string()), ("y", "if (q".to_string())]);
}
