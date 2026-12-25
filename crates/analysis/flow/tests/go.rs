//! Go, construct by construct.
mod support;
use aperture_analysis_flow::*;
use aperture_lang_go::Go;
use support::gaps;

fn ask(src: &str, q: &str) -> FileFlow {
    let f = support::ask(&Go, "a.go", src, q);
    assert_eq!(gaps(&f), [], "{src}");
    f
}
fn in_function(body: &str, q: &str) -> FileFlow { ask(&format!("package m\nfunc f(p, q T, r T) T {{ {body} }}"), q) }

// ---- Execution order ----
#[test]
fn sequence_and_if() {
    in_function("a(); b(); c()", "
        a() -> c() / b() = no
        a() -> failed = maybe");
    in_function("if x := g(); x { a() } else if q { b() } else { c() }; d()", "
        entry -> d() / g() = no
        entry -> d() / a() / b() / c() = no
        entry -> d() / a() / b() = sure");
}
#[test]
fn loops() {
    in_function("for i := 0; i < p; i++ { if q { continue }; if r { break }; a() }; b()", "
        continue -> i++ = sure
        continue -> a() / i++ = no
        break -> b() / i++ = sure
        entry -> b() / a() = sure");
    in_function("for p { a() }; b()", "a() -> b() / p#2 = no\na() -> a() = sure");
    in_function("for { a() }; b()", "a() -> b() = no");
    in_function("for i, x := range g() { a(i, x) }; b()", "
        g() -> g() = no
        a(i, x) -> a(i, x) = sure
        g() ~> x#2 = sure");
    in_function("o: for p { for q { if r { continue o }; break o }; a() }; b()", "
        continue o -> a() / p#2 = no
        break o -> b() / p#2 = sure");
    in_function("i := 0\nagain: a(); if p { goto again }; if q { goto end }; b()\nend: c()", "
        a() -> a() = sure
        goto end -> b() = no
        goto end -> c() = sure
        a() -> c() / b() = sure");
}
#[test]
fn switches() {
    in_function("switch p { case 1, 2: a(); fallthrough; case 3: b(); case 4: if q { break }; c(); default: d() }; e()", "
        a() -> b() = sure
        b() -> c() = no
        break -> e() = sure
        break -> c() = no
        entry -> e() / b() / c() / d() / break = no
        entry -> d() / 4 = no");
    in_function("switch { case p: a(); case q && r: b() }; e()", "
        entry -> b() / p#2 = no
        entry -> e() / a() / b() = sure");
    in_function("switch x := p.(type) { case int: a(x); case nil: b() }; e()", "
        p#2 ~> x#2 = sure
        a(x) -> b() = no");
    in_function("select { case x := <-p: a(x); case q <- r: b(); default: c() }; d()", "
        entry -> d() / a(x) / b() / c() = no
        a(x) -> b() = no
        p#2 ~> x#2 = sure");
    in_function("select {}; a()", "entry -> a() = no");
}
#[test]
fn defers_run_last_first_at_every_way_out() {
    in_function("defer a(); if p { return q }; defer b(); c(); return r", "
        return q -> exit / a() = no
        return q -> b() = no
        return r -> exit / b() = no
        return r -> exit / a() = no
        b() -> a() = sure
        a() -> b() = no
        c() -> failed / a() = no
        entry -> a() / c() = sure");
    in_function("defer a(g()); c()", "
        g() -> c() = sure
        a(g()) -> c() = no
        c() -> a(g()) = sure");
    in_function("if p { defer a() }; c()", "
        c() -> exit / a() = maybe
        c() -> a() = maybe");
    in_function("for p { defer a() }; c()", "c() -> a() = maybe\na() -> a() = maybe");
}
#[test]
fn panic_and_recover() {
    in_function("panic(p); a()", "entry -> a() = no\nentry -> failed = sure");
    in_function("defer a(); panic(p)", "panic(p) -> failed / a() = no\npanic(p) -> exit = maybe");
    in_function("defer func() { recover() }(); panic(p)", "panic(p) -> exit = maybe");
    in_function("defer func() { a() }(); panic(p)", "panic(p) -> exit = no");
    in_function("os.Exit(1); a()", "entry -> a() = maybe");
}
#[test]
fn short_circuit() {
    in_function("if a() && !b() || c() { d() }; e()", "
        a() -> d() / b() / c() = no
        a() -> d() / c() = sure
        a() -> e() / b() = sure");
}
#[test]
fn closures_are_apart() {
    let f = in_function("g := func() { a() }; go func() { b() }(); c()", "
        entry -> c() / a() / b() = sure
        a() -> c() = no");
    assert_eq!(f.functions.len(), 4);
}

// ---- Values ----
#[test]
fn variables() {
    in_function("x := p; x = q; use(x)", "p#2 ~> x#3 = no\nq#2 ~> x#3 = sure");
    in_function("x := p; if r { x := q; use(x) }; last(x)", "p#2 ~> x#4 = sure\nq#2 ~> x#4 = no");
    in_function("x, err := g(p); y, err := g(q); use(x, y, err)", "
        p#2 ~> x#2 = maybe
        q#2 ~> x#2 = maybe".replace("q#2 ~> x#2 = maybe", "q#2 ~> x#2 = no").as_str());
    in_function("var x, y = p, q; x, y = y, x; use(x, y)", "
        p#2 ~> x#4 = no
        p#2 ~> y#4 = sure");
    in_function("x := p + q; x += r; x++; use(x)", "p#2 ~> x#4 = sure\nr#2 ~> x#4 = sure");
    ask("package m\nvar g = 1\nfunc a(p T) { g = p }\nfunc b() { use(g) }", "p#2 ~> g#3 = maybe");
}
#[test]
fn objects_and_pointers() {
    in_function("s := S{A: p, B: q}; use(s.A)", "p#2 ~> s.A = sure\nq#2 ~> s.A = no");
    in_function("s := &S{A: p}; t := s; t.A = q; use(s.A)", "p#2 ~> s.A = maybe\nq#2 ~> s.A = maybe");
    in_function("x := p; y := &x; *y = q; use(x)", "p#2 ~> x#3 = maybe\nq#2 ~> x#3 = maybe");
    in_function("x := p; g(&x); use(x)", "p#2 ~> x#3 = maybe\ng(&x) ~> x#3 = maybe");
    in_function("v := []T{p, q}; use(v[0], v[r]); last(v[1:])", "
        p#2 ~> v[0] = sure
        q#2 ~> v[0] = no
        q#2 ~> v[r] = maybe
        q#2 ~> v[1:] = maybe");
    in_function("c := make(chan T); c <- p; use(<-c)", "p#2 ~> <-c = maybe");
}
#[test]
fn named_results() {
    let src = "package m\nfunc f(p T) (n T, err error) { defer func() { err = g(err) }(); n = p; if n { return 1, h }; return }";
    let f = ask(src, "h ~> err#4 = no".replace("err#4", "err#3").replace("no", "maybe").as_str());
    let r: Vec<String> = f.functions[1].results.iter().map(|r| f.place(r.0).span.text(src).to_string()).collect();
    assert!(r.contains(&"err".into()) && r.contains(&"n".into()), "{r:?}");
}
#[test]
fn parameters() {
    let f = ask("package m\nfunc (s *S) f(a, b T, c ...T) { g(a, c...) }", "a ~> a#2 = sure");
    let p: Vec<Position> = f.functions[1].parameters.iter().map(|p| p.position.clone()).collect();
    assert_eq!(p, [Position::Receiver, Position::At(0), Position::At(1), Position::Rest]);
}

// ---- What cannot be followed ----
#[test]
fn captured() {
    in_function("x := p; g := func() { x = q }; g(); use(x)", "p#2 ~> x#3 = maybe\nq#2 ~> x#3 = maybe");
}
#[test]
fn broken_code() {
    let f = support::read(&Go, "a.go", "package m\nfunc f(p T) { x := p +) BROKEN; use(x) }");
    assert_eq!(gaps(&f), [Why::Syntax]);
}

// ---- Found by the comparison with random programs ----
#[test]
fn a_deferred_call_that_only_a_panic_reaches() {
    in_function("for a() { defer b(); panic(c()) }", "b() -> failed = sure\nb() -> exit = maybe");
}
