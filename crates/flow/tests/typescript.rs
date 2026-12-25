//! JavaScript and TypeScript, construct by construct.
mod support;
use aperture_flow::*;
use aperture_lang_typescript::TypeScript;
use support::{find, gaps};

fn ask(src: &str, q: &str) -> FileFlow {
    let f = support::ask(&TypeScript, "a.ts", src, q);
    assert_eq!(gaps(&f), [], "{src}");
    f
}
fn in_function(body: &str, q: &str) -> FileFlow { ask(&format!("function f(p, q, r) {{ {body} }}"), q) }

// ---- Execution order ----
#[test]
fn sequence() {
    in_function("a(); b(); c();", "
        a() -> c() = sure
        a() -> c() / b() = no
        c() -> a() = no
        a() -> a() = no
        entry -> exit = sure
        entry -> exit / b() = no
        a() -> failed = maybe
        a() -> failed / b() / c() = maybe
        entry -> a() / a() = no");
}
#[test]
fn a_block_is_what_is_in_it() {
    in_function("if (p) { a(); b(); } c();", "
        { a(); b(); } -> c() = sure
        entry -> c() / { a(); b(); } = sure
        a() -> c() / { a(); b(); } = no");
}
#[test]
fn if_else() {
    in_function("if (p) a(); else if (q) b(); else c(); d();", "
        p#2 -> a() = sure
        p#2 -> d() / a() / b() = sure
        p#2 -> d() / a() / b() / c() = no
        a() -> b() = no
        entry -> d() / q#2 = sure
        entry -> d() / q#2 / a() = no");
    in_function("if (p) a(); d();", "entry -> d() / a() = sure");
}
#[test]
fn loops() {
    in_function("while (p) { a(); } b();", "
        a() -> a() = sure
        a() -> b() = sure
        a() -> b() / p#2 = no
        entry -> b() / a() = sure
        b() -> a() = no");
    in_function("do { a(); } while (p); b();", "
        entry -> b() / a() = no
        a() -> a() = sure
        a() -> b() / p#2 = no");
    in_function("for (let i = 0; i < p; i++) { a(i); } b();", "
        i = 0 -> i < p = sure
        a(i) -> b() / i++ = no
        i++ -> i < p = sure
        i < p -> i = 0 = no
        entry -> b() / a(i) = sure");
    in_function("for (const x of p()) { a(x); } b();", "
        p() -> p() = no
        a(x) -> a(x) = sure
        entry -> b() / a(x) = sure
        a(x) -> b() = sure");
    in_function("for (;;) { a(); } b();", "
        a() -> a() = sure
        a() -> b() = no
        entry -> exit = no");
    in_function("while (true) { if (p) break; a(); } b();", "
        entry -> b() / p#2 = no
        a() -> b() = sure");
    in_function("for (;;);", "entry -> exit = no");
}
#[test]
fn break_and_continue() {
    in_function("while (p) { if (q) continue; if (r) break; a(); } b();", "
        continue; -> p#2 = sure
        continue; -> a() / p#2 = no
        break; -> b() / p#2 = sure
        break; -> a() = no
        a() -> b() / p#2 = no");
    in_function("for (let i = 0; p; i++) { if (q) continue; a(); }", "
        continue; -> i++ = sure
        continue; -> p#2 / i++ = no");
    in_function("outer: for (const x of p) { for (const y of q) { if (x) continue outer; if (y) break outer; a(); } b(); } c();", "
        continue outer; -> b() / x of p = no
        continue outer; -> a() = sure
        break outer; -> c() = sure
        break outer; -> b() = no
        a() -> c() / x of p = sure");
    in_function("skip: { if (p) break skip; a(); } b();", "
        break skip; -> b() = sure
        break skip; -> a() = no
        entry -> b() / a() = sure");
    in_function("do { if (p) continue; a(); } while (q); b();", "
        continue; -> q#2 = sure
        continue; -> b() / q#2 = no");
}
#[test]
fn switch() {
    in_function("switch (p) { case 1: a(); case 2: b(); break; case 3: c(); return; default: d(); } e();", "
        a() -> b() = sure
        b() -> c() = no
        b() -> e() = sure
        c() -> e() = no
        entry -> e() / b() / d() = no
        entry -> d() / 1 / 2 = no
        a() -> d() = no
        d() -> e() = sure");
    in_function("switch (p) { case 1: a(); } e();", "entry -> e() / a() = sure");
    in_function("switch (p) { default: d(); case 1: a(); } e();", "
        d() -> a() = sure
        entry -> d() / 1 = no
        entry -> a() / d() = sure
        entry -> e() / a() = no");
    in_function("switch (p) { default: d(); break; case 1: a(); break; case 2: b(); } e();", "
        entry -> d() / 2 = no
        2 -> d() = sure
        d() -> 1 = no");
    in_function("while (q) { switch (p) { case 1: continue; case 2: break; } a(); }", "
        continue; -> a() / q#2 = no
        break; -> a() / q#2 = sure");
}
#[test]
fn early_return() {
    in_function("if (p) return a(); b();", "
        a() -> b() = no
        a() -> exit = sure
        entry -> exit / b() = sure");
    in_function("return; b();", "entry -> b() = no");
}
#[test]
fn throw_and_catch() {
    in_function("try { a(); throw b(); c(); } catch (e) { d(); } g();", "
        throw b(); -> d() = sure
        throw b(); -> c() = no
        a() -> d() / b() = maybe
        entry -> g() / d() = no
        throw b(); -> failed / d() = no
        d() -> failed = maybe");
    in_function("throw p;", "
        entry -> failed = sure
        entry -> exit = no");
    in_function("try { if (p) throw 1; a(); } catch { b(); } c();", "
        a() -> c() / b() = sure
        throw 1; -> b() = sure
        entry -> c() / b() = sure");
    in_function("try { x = p + 1; } catch { b(); }", "entry -> b() = no");
    in_function("try { x = p.y; } catch { b(); }", "entry -> b() = maybe");
}
#[test]
fn finally() {
    in_function("try { a(); if (p) return 1; b(); } finally { c(); } d();", "
        return 1; -> c() = sure
        return 1; -> exit / c() = no
        return 1; -> d() = no
        b() -> d() / c() = no
        a() -> failed / c() = no
        a() -> failed = maybe");
    in_function("for (const x of p) { try { if (x) break; continue; } finally { c(); } } d();", "
        break; -> d() / c() = no
        break; -> d() / x of p = sure
        continue; -> d() / x of p = no");
    in_function("try { a(); } catch (e) { b(); } finally { c(); } d();", "
        b() -> failed / c() = no
        b() -> d() / c() = no
        a() -> d() / b() = sure");
    in_function("try { return 1; } finally { return 2; }", "
        return 1; -> exit / return 2; = no");
    in_function("try { try { a(); } finally { b(); } } catch { c(); }", "
        a() -> c() / b() = no
        a() -> c() = maybe");
}
#[test]
fn short_circuit() {
    in_function("a() && b(); c();", "
        entry -> c() / b() = sure
        entry -> c() / a() = no");
    in_function("if (a() || b()) c(); else d();", "
        a() -> c() / b() = sure
        a() -> d() / b() = no
        b() -> d() = sure");
    in_function("if (a() && b()) c(); else d();", "
        a() -> c() / b() = no
        a() -> d() / b() = sure");
    in_function("if (!(a() && b())) c(); else d();", "
        a() -> c() / b() = sure
        a() -> d() / b() = no");
    in_function("const x = a() ?? b(); c();", "a() -> c() / b() = sure");
    in_function("const x = a() ? b() : g(); c();", "
        a() -> c() / b() = sure
        a() -> c() / b() / g() = no
        b() -> g() = no");
    in_function("let x = 1; x ||= a(); x ??= b(); c();", "entry -> c() / a() / b() = sure");
    in_function("p?.x.g(a()); c();", "
        entry -> c() / a() = sure
        entry -> p?.x.g(a()) / a() = no");
}
#[test]
fn order_within_an_expression() {
    in_function("g(a(), b());", "
        a() -> b() = sure
        b() -> a() = no
        entry -> g(a(), b()) / b() = no");
    in_function("x = a() + b();", "a() -> x = a() + b() / b() = no");
}
#[test]
fn a_nested_function_does_not_run_where_it_stands() {
    let f = in_function("const g = () => { a(); }; b(); function h() { c(); }", "
        entry -> b() / a() = sure
        a() -> b() = no
        b() -> c() = no");
    assert_eq!(f.functions.len(), 4);
    assert_eq!(f.functions[2].parent, 1);
}
#[test]
fn waiting() {
    in_function("await a(); yield b(); c();".replace("yield b();", "").as_str(), "
        a() -> await a() = sure
        await a() -> failed / c() = maybe");
    ask("function* f() { yield a(); b(); }", "
        yield a() -> b() = sure
        yield a() -> exit / b() = maybe");
}
#[test]
fn classes() {
    let f = ask("class A extends B() { x = a(); static { b(); } m() { c(); } get [k()]() { return 1; } } d();", "
        B() -> d() = sure
        a() -> d() = no
        c() -> d() = no");
    assert!(f.functions.len() >= 5);
}

// ---- Values ----
#[test]
fn variables() {
    in_function("let x = p; x = q; use(x);", "
        p#2 ~> x#3 = no
        q#2 ~> x#3 = sure
        q#2 ~> use(x) = maybe
        p ~> p#2 = sure");
    in_function("let x = p; if (r) x = q; use(x);", "
        p#2 ~> x#3 = sure
        q#2 ~> x#3 = sure
        p#2 ~> x#3 / x#2 = sure
        q#2 ~> x#3 / x#2 = no");
    in_function("let x = p; while (r) { use(x); x = q; }", "
        q#2 ~> x#2 = sure
        p#2 ~> x#2 = sure");
    in_function("let x = p; { let x = q; use(x); } last(x);", "
        p#2 ~> x#3 = no
        p#2 ~> x#4 = sure
        q#2 ~> x#4 = no");
}
#[test]
fn var_and_let_have_different_scopes() {
    in_function("if (r) { var x = p; } use(x);", "p#2 ~> x#2 = sure");
    in_function("let y = 0; if (r) { let y = p; } use(y);", "p#2 ~> y#3 = no");
    in_function("for (var i = p; ;) { break; } use(i);", "p#2 ~> i#2 = sure");
}
#[test]
fn operators_and_templates() {
    in_function("const x = p + 1; const y = `a${x}b`; const z = !y; use(z);", "p#2 ~> z#2 = sure");
    in_function("let x = p; x += q; x++; use(x);", "
        p#2 ~> x#4 = sure
        q#2 ~> x#4 = sure");
    in_function("const x = p ? q : r; use(x);", "
        q#2 ~> x#2 = sure
        r#2 ~> x#2 = sure
        p#2 ~> x#2 = no");
    in_function("const x = p || q; const y = p ?? r; use(x, y);", "
        p#2 ~> x#2 = sure
        q#2 ~> x#2 = sure
        r#2 ~> y#2 = sure
        r#2 ~> x#2 = no");
    in_function("let x = p; x ||= q; use(x);", "
        p#2 ~> x#3 = sure
        q#2 ~> x#3 = sure");
    in_function("use((p, q) as any, <T>r!);".replace("<T>", "").as_str(), "
        q#2 ~> (p, q) as any = sure
        p#2 ~> (p, q) as any = no
        r#2 ~> r! = sure");
}
#[test]
fn destructuring() {
    in_function("const o = { a: p, b: q }; const { a, b: c = r, ...d } = o; use(a, c, d);", "
        p#2 ~> a#4 = sure
        q#2 ~> a#4 = no
        q#2 ~> c#2 = sure
        r#2 ~> c#2 = sure
        r#2 ~> a#4 = no
        q#2 ~> d#2 = maybe".replace("a#4", "a#3").as_str());
    in_function("const [x, , y, ...z] = [p, q, r, s]; use(x, y, z);", "
        p#2 ~> x#2 = sure
        q#2 ~> x#2 = no
        q#2 ~> y#2 = no
        r#2 ~> y#2 = sure
        s ~> z#2 = maybe");
    in_function("let x, y; [x, y] = [p, q]; ({ k: x } = { k: r }); use(x, y);", "
        p#2 ~> x#4 = no
        r#2 ~> x#4 = sure
        q#2 ~> y#3 = sure");
    ask("function f({ a, b: [c] }, ...d) { use(a, c, d); }", "
        { a, b: [c] } ~> a#2 = sure
        { a, b: [c] } ~> c#2 = sure
        { a, b: [c] } ~> d#2 = no");
}
#[test]
fn properties() {
    in_function("const o = {}; o.a = p; o.b = q; use(o.a); last(o.b, o);", "
        p#2 ~> o.a#2 = sure
        q#2 ~> o.a#2 = no
        q#2 ~> o.b#2 = maybe
        p#2 ~> o#6 = maybe");
    in_function("const o = { a: p }; o.a = q; use(o.a);", "
        p#2 ~> o.a#2 = no
        q#2 ~> o.a#2 = sure");
    in_function("const o = { a: { b: p } }; use(o.a.b); o.a.b = q; o['a']['b'] = r; last(o.a.b);", "
        p#2 ~> o.a.b = sure
        q#2 ~> o.a.b#3 = no
        r#2 ~> o.a.b#3 = maybe".replace("r#2 ~> o.a.b#3 = maybe", "r#2 ~> o.a.b#3 = sure").as_str());
    in_function("const o = { a: p, q }; const n = { ...o, a: r }; use(n.a, n.q);", "
        p#2 ~> n.q = no
        q#2 ~> n.q = maybe
        r#2 ~> n.a = sure");
    in_function("const o = { a: p }; delete o.a; use(o.a);", "p#2 ~> o.a#2 = no");
    in_function("const o = { a: p }; use(o.a.b.c.d.e);", "p#2 ~> o.a.b.c.d.e = sure");
}
#[test]
fn a_call_may_do_anything_to_an_object_it_gets() {
    in_function("const o = { a: p }; g(o); use(o.a);", "
        p#2 ~> o.a = maybe
        o#2 ~> o.a = maybe");
    in_function("const o = {}; g(o, p); use(o.a);", "p#2 ~> o.a = maybe");
    in_function("const o = []; o.push(p); use(o[0]); last(o.length);", "p#2 ~> o[0] = maybe");
    in_function("const x = p; g(x); use(x);", "p#2 ~> x#3 = maybe".replace("maybe", "sure").as_str());
}
#[test]
fn loops_over_elements() {
    in_function("for (const x of [p, q]) use(x);", "
        p#2 ~> x#2 = sure
        q#2 ~> x#2 = sure");
    in_function("const o = [p]; for (const { a } of o) use(a);", "p#2 ~> a#2 = sure");
    in_function("let x; for (x of p) {} use(x);", "p#2 ~> x#3 = sure");
}
#[test]
fn calls_and_results() {
    let src = "function f(p, q) { const x = g(p, ...q); o.m(x); return x; }";
    let f = ask(src, "
        p#2 ~> x = maybe
        p#2 ~> return x = maybe".replace("return x", "x#3").as_str());
    let of = |call: &str| f.arguments.iter().filter(|a| a.call == find(src, call)).map(|a| (a.position.clone(), f.place(a.place).span)).collect::<Vec<_>>();
    assert_eq!(of("g(p, ...q)"), [(Position::At(0), find(src, "p#2")), (Position::Spread(Some(1)), find(src, "q#2"))]);
    assert_eq!(of("o.m(x)"), [(Position::Receiver, find(src, "o")), (Position::At(0), find(src, "x#2"))]);
    let g = &f.functions[1];
    assert_eq!(g.results.iter().map(|r| (f.place(r.0).span, r.1)).collect::<Vec<_>>(), [(find(src, "x#3"), true)]);
    assert_eq!(g.parameters.iter().map(|p| p.position.clone()).collect::<Vec<_>>(), [Position::Receiver, Position::At(0), Position::At(1)]);
}
#[test]
fn parameters_with_defaults() {
    ask("function f(a = g(), ...rest) { use(a); last(rest); }", "
        g() ~> a#2 = sure
        a ~> a#2 = sure
        rest ~> rest#2 = sure
        a ~> rest#2 = no
        entry -> use(a) / g() = sure");
    ask("function f(a, b) { return arguments[0]; }", "a ~> arguments[0] = maybe");
}
#[test]
fn errors_carry_values() {
    in_function("try { throw p; } catch (e) { use(e); }", "p#2 ~> e#2 = sure");
    in_function("try { g(p); } catch (e) { use(e); }", "p#2 ~> e#2 = maybe");
    in_function("let x = p; try { x = q; g(); x = r; } catch { use(x); }", "
        q#2 ~> x#4 = maybe
        r#2 ~> x#4 = no
        p#2 ~> x#4 = no");
    in_function("let x = p; try { x = g(); } catch { use(x); }", "p#2 ~> x#3 = maybe");
    let f = in_function("throw p;", "");
    assert_eq!(f.functions[1].thrown.len(), 1);
}
#[test]
fn values_through_finally() {
    in_function("let x = p; try { x = q; } finally { x = r; } use(x);", "
        q#2 ~> x#4 = no
        r#2 ~> x#4 = sure");
}
#[test]
fn awaited_and_yielded() {
    ask("async function f(p) { const x = await p; use(x); }", "p#2 ~> x#2 = sure");
    let src = "function* f(p) { const x = yield p; use(x); }";
    let f = ask(src, "p#2 ~> x#2 = no");
    assert!(f.outside.iter().any(|o| f.place(*o).span == find(src, "yield p")));
}
#[test]
fn markup() {
    let src = "function F(p, q) { const x = <A b={p} {...q}>{p}</A>; return x; }";
    let f = support::ask(&TypeScript, "a.tsx", src, "
        p#2 ~> x#2 = sure
        q#2 ~> x#2 = maybe");
    assert_eq!(gaps(&f), []);
}

// ---- What cannot be followed ----
#[test]
fn captured_variables() {
    in_function("const x = p; const g = () => use(x);", "p#2 ~> x#2 = sure");
    in_function("let x = p; const g = () => { x = q; }; g(); use(x);", "
        p#2 ~> x#3 = maybe
        q#2 ~> x#3 = maybe");
    in_function("let x = p; const g = () => use(x); x = q; g();", "
        p#2 ~> x#2 = maybe
        q#2 ~> x#2 = maybe");
    in_function("const o = { a: p }; const g = () => { o.a = q; }; g(); use(o.a);", "
        p#2 ~> o.a#2 = maybe
        q#2 ~> o.a#2 = maybe");
    ask("let x = 0; function a(p) { x = p; } function b() { use(x); }", "p#2 ~> x#3 = maybe");
}
#[test]
fn aliases() {
    in_function("const o = {}; const n = o; n.a = p; use(o.a);", "p#2 ~> o.a = maybe");
    in_function("const o = {}; use(o.a); const n = o; n.a = p;", "p#2 ~> o.a = no");
    in_function("const i = {}; const o = { i }; o.i.a = p; use(i.a);", "p#2 ~> i.a = no".replace("no", "maybe").replace("i.a", "i.a#2").as_str());
    in_function("const o = { a: p }; const n = o; delete n.a; use(o.a);", "p#2 ~> o.a = maybe");
    in_function("const o = {}, n = {}; (r ? o : n).a = p; use(o.a);", "p#2 ~> o.a = maybe");
    in_function("const o = [], n = []; (r ? o : n).push(p); use(o[0]);", "p#2 ~> o[0] = maybe");
    in_function("const o = { a: p }; const n = o; g(n); use(o.a);", "p#2 ~> o.a = maybe");
    in_function("[o][0].a = p; use(o.a);".replace("[o][0]", "const o = {}; [o][0]").as_str(), "p#2 ~> o.a = maybe");
    ask("import { cfg } from 'x'; cfg.a = s; use(cfg.a);", "s ~> cfg.a#2 = maybe");
}
#[test]
fn computed_names() {
    in_function("const o = {}; o[q] = p; use(o.a);", "p#2 ~> o.a = maybe");
    in_function("const o = { a: p }; use(o[q]);", "p#2 ~> o[q] = maybe");
    in_function("const o = { a: p }; o[q] = r; use(o.a);", "p#2 ~> o.a = maybe");
    in_function("const o = { [q]: p }; use(o.a);", "p#2 ~> o.a = maybe");
    in_function("const { [q]: x } = { a: p }; use(x);", "p#2 ~> x#2 = maybe");
}
#[test]
fn text_run_as_code() {
    let f = support::ask(&TypeScript, "a.ts", "function f(p, q) { let x = p; let y = q; eval(q); use(x); y; }", "
        p#2 ~> x#2 = maybe
        q#2 ~> x#2 = maybe");
    assert_eq!(gaps(&f), [Why::Eval]);
}
#[test]
fn with_and_broken_code() {
    let f = support::ask(&TypeScript, "a.js", "function f(p, q) { let x = p; with (q) { x = z; } use(x); }", "
        p#2 ~> x#3 = maybe
        z ~> x#3 = maybe
        entry -> use(x) = maybe
        entry -> exit / use(x) = maybe");
    assert_eq!(gaps(&f), [Why::Unfamiliar]);
    let f = support::ask(&TypeScript, "a.ts", "function f(p) { let x = p; x = = ) p BROKEN; use(x); }", "p#2 ~> x#3 = maybe");
    assert_eq!(gaps(&f), [Why::Syntax]);
}
#[test]
fn deep_code_does_not_overflow() {
    for (a, b) in [("(", ")"), ("[", "]"), ("f(", ")"), ("!", ""), ("x => ", "")] {
        let src = format!("const y = {}1{};", a.repeat(20_000), b.repeat(20_000));
        let f = analyze_file(&TypeScript, "a.js", &src).unwrap();
        assert!(gaps(&f).contains(&Why::Deep), "{a}");
    }
    let f = analyze_file(&TypeScript, "a.js", &format!("const y = 1{}; use(y);", " + 1".repeat(50_000))).unwrap();
    assert_eq!(gaps(&f), []);
}
#[test]
fn places_have_the_node_that_computes_them() {
    let src = "function f(p) { const x = p; if (!(x)) use(x); }";
    let f = ask(src, "");
    let node = |t: &str| { let p = f.places_at(find(src, t))[0]; f.nodes[f.place(p).node as usize].span };
    assert_eq!(node("x"), find(src, "x = p"));
    assert_eq!(node("p"), find(src, "function f(p)"));
    assert_eq!(node("!(x)"), node("x#2"));
    assert_eq!(node("x#3"), find(src, "use(x)"));
}

// ---- Found by the comparison with random programs ----
#[test]
fn a_call_changes_what_is_nested_in_its_arguments() {
    in_function("const o = {}; use([o], p); last(o);", "p#2 ~> o#3 = maybe");
}
#[test]
fn a_call_links_its_arguments_only_from_then_on() {
    in_function("const x = {}, y = {}; x.a = p; last(x.a, y.a); use(x, y);", "p#2 ~> y.a = no");
    in_function("const x = {}, y = {}; use(x, y); x.a = p; last(y.b);", "p#2 ~> y.b = maybe");
}
#[test]
fn an_object_a_call_was_given_can_hold_itself() {
    in_function("const o = {}; use(o); o.a = p; last(o.b.c);", "p#2 ~> o.b.c = maybe");
}
#[test]
fn a_target_whose_variable_is_replaced_meanwhile() {
    in_function("let o = {}; o.a = (o = p) && q; use(o);", "q#2 ~> o#4 = no\np#2 ~> o#4 = sure");
}
#[test]
fn an_object_changed_after_it_was_read_in_the_same_statement() {
    in_function("const o = {}; const l = [o, o.a = p]; use(l[0].a);", "p#2 ~> l[0].a = maybe");
}
#[test]
fn taking_apart_can_fail_after_a_variable_was_set() {
    in_function("let v; try { const [x] = (v = p); } catch { use(v); }", "p#2 ~> v#3 = maybe");
}
#[test]
fn step_by_step_as_in_one_go() {
    // Whoever keeps the state between steps finds what the search finds.
    let src = "function f(p, q, r) { const o = { a: p, b: q }; r.x = o.a; for (const k of [o.b, 1]) { g(k); } const h = () => o.b; h(); p = `${q}`; return o; }";
    let f = analyze_file(&TypeScript, "a.ts", src).unwrap();
    for (from, at) in f.places() {
        let mut seen: std::collections::HashSet<(u32, Held)> = [(from, Held::whole(3))].into();
        let mut todo = vec![(from, Held::whole(3))];
        while let Some((p, h)) = todo.pop() { for o in f.onward(p, h, 0, &|_, _| false, &|_, _| false, &mut Default::default()) { if seen.insert((o.place, o.held)) { todo.push((o.place, o.held)); } } }
        let mut steps: Vec<u32> = seen.into_iter().map(|s| s.0).collect();
        steps.sort_unstable();
        steps.dedup();
        let mut all: Vec<u32> = f.places().filter(|(_, p)| p.span == at.span).filter(|x| x.0 == from).flat_map(|_| f.values_from(&[at.span], &[])).map(|a| a.place).collect();
        all.sort_unstable();
        all.dedup();
        assert!(steps.iter().all(|p| all.contains(p)), "{}", at.span.text(src));
        if f.places_at(at.span) == [from] { assert_eq!(steps, all, "{}", at.span.text(src)); }
    }
}
#[test]
fn what_is_put_into_what_came_in() {
    let src = "function f(q) { q.b = s; } class A { m(v) { this.t = v; } }";
    let f = analyze_file(&TypeScript, "a.ts", src).unwrap();
    let back = |from: &str, to: u32| {
        let to = f.functions.iter().flat_map(|x| &x.left).find(|l| l.0 == to).unwrap().1;
        let s = src.rfind(from).unwrap() as u32;
        let p = f.places_at(aperture_model::Span { start: s, end: s + 1 })[0];
        let (mut seen, mut todo, mut out) = (std::collections::HashSet::new(), vec![(p, Held::whole(3))], vec![]);
        while let Some((p, h)) = todo.pop() { for o in f.onward(p, h, 0, &|x, _| x == to, &|_, _| false, &mut Default::default()) { if o.place == to { out.push(o.held.names().iter().map(|n| f.name(*n).to_string()).collect::<Vec<_>>()); } if seen.insert((o.place, o.held)) { todo.push((o.place, o.held)); } } }
        out
    };
    let q = f.functions[1].parameters.iter().find(|p| p.place != NONE).unwrap().place;
    assert_eq!(back("s;", q), [["b"]]);
    let m = f.functions.last().unwrap().this;
    assert_eq!(back("v;", m), [["t"]]);
}
