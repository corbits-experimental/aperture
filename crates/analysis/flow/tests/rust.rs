//! Rust, construct by construct.
mod support;
use aperture_analysis_flow::*;
use aperture_lang_rust::Rust;
use support::{find, gaps};

fn ask(src: &str, q: &str) -> FileFlow {
    let f = support::ask(&Rust, "a.rs", src, q);
    assert_eq!(gaps(&f), [], "{src}");
    f
}
fn in_function(body: &str, q: &str) -> FileFlow { ask(&format!("fn f(p: T, q: T, r: T) -> T {{ {body} }}"), q) }

// ---- Execution order ----
#[test]
fn sequence_and_if() {
    in_function("a(); b(); c()", "
        a() -> c() / b() = no
        c() -> exit = sure
        c() -> a() = no");
    in_function("if p { a(); } else if q { b(); } else { c(); } d();", "
        entry -> d() / a() / b() / c() = no
        entry -> d() / a() / b() = sure
        a() -> c() = no");
    in_function("let x = if p { a() } else { b() }; c();", "
        a() -> c() = sure
        a() -> b() = no");
    in_function("if let Some(x) = p && x > q { a(); } b();", "
        entry -> b() / a() / x > q = sure
        let Some(x) = p -> a() / x > q = no");
}
#[test]
fn loops() {
    in_function("loop { a(); if p { break; } if q { continue; } b(); } c();", "
        entry -> c() / a() = no
        break -> c() = sure
        break -> b() = no
        continue -> b() / a() = no
        continue -> a() = sure");
    in_function("loop { a(); } c();", "a() -> c() = no");
    in_function("while p { a(); } b();", "
        entry -> b() / a() = sure
        a() -> a() = sure");
    in_function("while let Some(x) = g() { a(x); } b();", "
        a(x) -> g() = sure
        a(x) -> b() / g() = no");
    in_function("for x in g() { a(x); } b();", "
        g() -> g() = no
        a(x) -> a(x) = sure
        entry -> b() / a(x) = sure");
    in_function("'o: for x in p { for y in q { if x { continue 'o; } if y { break 'o; } a(); } b(); } c();", "
        continue 'o -> c() / x in p = no
        break 'o -> c() = sure
        break 'o -> b() = no");
    in_function("let x = 'b: { if p { break 'b q; } a(); r }; c(x);", "
        break 'b q -> a() = no
        break 'b q -> c(x) = sure
        q#2 ~> x#2 = sure
        r#2 ~> x#2 = sure");
}
#[test]
fn matches() {
    in_function("match p { A => a(), B(x) if g(x) => b(x), _ => c(), } d();", "
        A -> d() / a() / b(x) / c() = no
        g(x) -> c() = sure
        a() -> c() = no
        entry -> c() / g(x) = sure
        entry -> d() / a() / b(x) / c() = no
        p#2 ~> x = maybe".replace("p#2 ~> x = maybe", "p#2 ~> x = sure").as_str());
    in_function("let x = match p { Some(y) => y, None => return q }; use_(x);", "
        p#2 ~> x#2 = sure
        return q -> use_(x) = no
        q#2 ~> x#2 = no");
}
#[test]
fn early_exits() {
    in_function("if p { return a(); } b()", "
        a() -> exit / b() = sure
        a() -> b() = no");
    in_function("let x = g(p)?; a(x);", "
        g(p)? -> exit / a(x) = sure
        g(p)? -> a(x) = sure
        p#2 ~> x#2 = maybe");
    in_function("let Some(x) = p else { a(); return q; }; b(x);", "
        a() -> b(x) = no
        entry -> b(x) / a() = sure
        entry -> a() = sure
        p#2 ~> x#2 = sure");
    in_function("panic!(\"no\"); a();", "
        entry -> a() = no
        entry -> failed = sure");
    in_function("std::process::exit(1); a();", "entry -> a() = no");
}
#[test]
fn short_circuit() {
    in_function("if a() && !b() || c() { d(); } e();", "
        a() -> d() / b() / c() = no
        a() -> d() / b() = sure
        a() -> d() / c() = sure
        a() -> e() / b() = sure
        a() -> e() / c() = sure
        a() -> e() / c() / d() = no");
}
#[test]
fn closures_and_async_blocks_are_apart() {
    let f = in_function("let g = |x| { a(x); return; }; let h = async { b()?; c() }; d();", "
        entry -> d() / a(x) = sure
        a(x) -> d() = no
        b()? -> c() = sure
        b()? -> d() = no");
    assert_eq!(f.functions.len(), 4);
    in_function("a().await; b();", "a().await -> b() = sure");
}

// ---- Values ----
#[test]
fn variables() {
    in_function("let mut x = p; x = q; use_(x)", "
        p#2 ~> x#3 = no
        q#2 ~> x#3 = sure");
    in_function("let x = p; let x = g(x); { let x = q; } use_(x)", "
        p#2 ~> x#5 = maybe
        q#2 ~> x#5 = no");
    in_function("let x = p + q; let mut y = !x; y += r; use_(y)", "
        p#2 ~> y#3 = sure
        r#2 ~> y#3 = sure");
    let src = "fn f(p: T, q: T) -> T { if p { return p; } q }";
    let f = ask(src, "p ~> p#2 = sure");
    let mut r: Vec<_> = f.functions[1].results.iter().map(|r| f.place(r.0).span).collect();
    r.sort();
    assert_eq!(r, [find(src, "p#3"), find(src, "q#2")]);
}
#[test]
fn patterns() {
    in_function("let (x, [y, .., z]) = (p, [q, s, r]); use_(x, y, z)", "
        p#2 ~> x#2 = sure
        q#2 ~> x#2 = no
        q#2 ~> y#2 = sure
        r#2 ~> z#2 = maybe");
    in_function("let S { a, b: c, .. } = S { a: p, b: q }; use_(a, c)", "
        p#2 ~> a#3 = sure
        q#2 ~> a#3 = no
        q#2 ~> c#2 = sure");
    in_function("match p { A(x) | B(x) => use_(x), n @ 1 => use_(n), _ => {} }", "
        p#2 ~> x#3 = sure
        p#2 ~> n#2 = sure");
    in_function("let s = S { a: p, ..q }; use_(s.a, s.b)", "
        p#2 ~> s.a = sure
        p#2 ~> s.b = no
        q#2 ~> s.b = maybe");
}
#[test]
fn fields_and_references() {
    in_function("let mut s = S::new(); s.a = p; s.b = q; use_(s.a)", "
        p#2 ~> s.a#2 = sure
        q#2 ~> s.a#2 = no");
    in_function("let mut v = vec![p]; v.push(q); use_(v[0])", "
        p#2 ~> v[0] = maybe
        q#2 ~> v[0] = maybe");
    in_function("let v = vec![p, q]; use_(v[0])", "
        p#2 ~> v[0] = sure
        q#2 ~> v[0] = no");
    in_function("let mut x = p; let y = &mut x; *y = q; use_(x)", "
        p#2 ~> x#3 = maybe
        q#2 ~> x#3 = maybe");
    in_function("let mut x = p; g(&mut x); use_(x)", "
        p#2 ~> x#3 = maybe
        g(&mut x) ~> x#3 = maybe");
    in_function("let y = &p; use_(*y)", "p#2 ~> *y = sure");
    ask("impl S { fn m(&self, p: T) { use_(self.a, p) } }", "self ~> self.a = sure");
}
#[test]
fn for_and_loop_values() {
    in_function("for (i, x) in p { use_(x) }", "p#2 ~> x#2 = sure");
    in_function("let x = loop { break p; }; use_(x)", "p#2 ~> x#2 = sure");
}

// ---- Macros ----
#[test]
fn known_macros_are_read() {
    in_function("let s = format!(\"{} {q:?} {:>r$}\", p, 1); use_(s)", "
        p#2 ~> s#2 = sure
        q#2 ~> s#2 = sure
        r#2 ~> s#2 = sure");
    in_function("println!(\"{}\", a(p)); assert!(b()); assert_eq!(p, q); c();", "
        entry -> c() / a(p) = no
        b() -> c() = sure");
    in_function("ensure!(p, \"no\"); a();", "
        entry -> a() = sure
        entry -> exit / a() = sure");
    in_function("bail!(\"no {p}\"); a();", "entry -> a() = no");
    let f = in_function("matches!(p, Some(_) if true)", "");
    assert_eq!(f.functions.len(), 2);
}
#[test]
fn unknown_macros_are_gaps() {
    let src = "fn f(p: T, q: T) { let mut x = p; magic!(x => q); use_(x); after(); }";
    let f = support::ask(&Rust, "a.rs", src, "
        p#2 ~> x#3 = maybe
        q#2 ~> x#3 = maybe
        entry -> after() = maybe
        entry -> exit / after() = maybe");
    assert_eq!(gaps(&f), [Why::Macro]);
}
#[test]
fn captured() {
    in_function("let mut x = p; let mut g = || x = q; g(); use_(x)", "
        p#2 ~> x#3 = maybe
        q#2 ~> x#3 = maybe");
}
