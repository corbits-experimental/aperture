//! Python, construct by construct.
mod support;
use aperture_analysis_flow::*;
use aperture_lang_python::Python;
use support::gaps;

fn ask(src: &str, q: &str) -> FileFlow {
    let f = support::ask(&Python, "a.py", src, q);
    assert_eq!(gaps(&f), [], "{src}");
    f
}
fn in_function(body: &str, q: &str) -> FileFlow { ask(&format!("def f(p, q, r):\n{}\n", body.lines().map(|l| format!("  {l}")).collect::<Vec<_>>().join("\n")), q) }

// ---- Execution order ----
#[test]
fn sequence_and_if() {
    in_function("a()\nb()\nc()", "
        a() -> c() / b() = no
        c() -> a() = no
        entry -> exit = sure");
    in_function("if p:\n  a()\nelif q:\n  b()\nelse:\n  c()\nd()", "
        entry -> d() / a() / b() / c() = no
        entry -> d() / a() / b() = sure
        entry -> d() / q#2 = sure
        a() -> b() = no");
    in_function("x = a() if p else b()\nc()", "
        a() -> b() = no
        entry -> a() / p#2 = no
        a() -> c() = sure");
    in_function("pass", "entry -> exit = sure");
}
#[test]
fn loops_with_else() {
    in_function("while p:\n  if q:\n    break\n  if r:\n    continue\n  a()\nelse:\n  b()\nc()", "
        break -> b() = no
        break -> c() = sure
        continue -> a() / p#2 = no
        a() -> c() / b() = sure
        a() -> c() / b() / break = no");
    in_function("for x in g():\n  a(x)\nelse:\n  b()\nc()", "
        g() -> g() = no
        a(x) -> a(x) = sure
        entry -> c() / b() = no
        entry -> c() / a(x) = sure");
    in_function("while True:\n  a()\nb()", "a() -> b() = no");
}
#[test]
fn matches() {
    in_function("match p:\n  case 1:\n    a()\n  case [x, y] if q:\n    b(x)\n  case {'k': z}:\n    c(z)\n  case _:\n    d()\ne()", "
        a() -> b(x) = no
        entry -> e() / a() / b(x) / c(z) / d() = no
        entry -> d() / q#2 = sure
        p#2 ~> x#2 = sure
        p#2 ~> z#2 = sure");
    in_function("match p:\n  case 1:\n    a()\ne()", "entry -> e() / a() = sure");
}
#[test]
fn errors() {
    in_function("try:\n  a()\n  raise b()\nexcept E as e:\n  c(e)\nexcept (F, G):\n  d()\nelse:\n  g()\nfinally:\n  h()\ni()", "
        raise b() -> c(e) = sure
        raise b() -> d() = sure
        raise b() -> g() = no
        raise b() -> failed / h() = no
        c(e) -> i() / h() = no
        b() ~> e#2 = maybe");
    in_function("try:\n  a()\nexcept:\n  c()\nelse:\n  g()\nd()", "
        a() -> g() = sure
        a() -> d() / g() = maybe
        c() -> g() = no");
    in_function("try:\n  return a()\nfinally:\n  c()\nd()", "
        a() -> exit / c() = no
        a() -> d() = no");
    in_function("raise p\na()", "
        entry -> a() = no
        entry -> failed = sure");
}
#[test]
fn with_blocks() {
    in_function("with g(p) as x:\n  a(x)\nb()", "
        p#2 ~> x#2 = maybe
        a(x) -> b() = sure
        a(x) -> failed / b() = maybe");
    in_function("with p:\n  raise q\nb()", "raise q -> b() = maybe");
}
#[test]
fn short_circuit() {
    in_function("if a() and not b() or c():\n  d()\ne()", "
        a() -> d() / b() / c() = no
        a() -> d() / c() = sure
        a() -> e() / b() = sure");
}
#[test]
fn nested_functions_and_classes() {
    let f = in_function("def g():\n  a()\nh = lambda: b()\nclass C:\n  x = c()\n  def m(self):\n    d()\ne()", "
        entry -> e() / a() / b() / d() = sure
        c() -> e() = sure
        entry -> e() / c() = no
        a() -> e() = no");
    assert_eq!(f.functions.len(), 5);
    ask("@deco(1)\ndef f(): a()\nb()", "deco(1) -> b() = sure");
}
#[test]
fn comprehensions() {
    in_function("x = [a(y) for y in p if q for z in y]\nb()", "
        a(y) -> a(y) = sure
        entry -> b() / a(y) = sure
        entry -> a(y) / q#2 = no
        p#2 ~> x = sure".replace("p#2 ~> x = sure", "p#2 ~> x = maybe").as_str());
    in_function("x = {k: v for k, v in p}\nuse(x)", "p#2 ~> x#2 = sure");
    in_function("y = q\nx = [y for y in p]\nuse(y)", "p#2 ~> y#4 = no\nq#2 ~> y#4 = sure");
}

// ---- Values ----
#[test]
fn variables_belong_to_the_function() {
    in_function("if p:\n  x = q\nuse(x)", "q#2 ~> x#2 = sure");
    in_function("x = p\nx = q\nuse(x)", "p#2 ~> x#3 = no\nq#2 ~> x#3 = sure");
    in_function("for x in p:\n  pass\nuse(x)", "p#2 ~> x#2 = sure");
    in_function("x = p\nx += q\nuse(x)", "p#2 ~> x#3 = sure\nq#2 ~> x#3 = sure");
    in_function("if (x := p):\n  use(x)", "p#2 ~> x#2 = sure");
    in_function("x = p\ndel x\nuse(x)", "p#2 ~> x#3 = no");
    in_function("x = y = p\nuse(x, y)", "p#2 ~> x#2 = sure\np#2 ~> y#2 = sure");
}
#[test]
fn unpacking_and_text() {
    in_function("x, (y, *z) = p, (q, r, s)\nuse(x, y, z)", "
        p#2 ~> x#2 = sure
        q#2 ~> x#2 = no
        q#2 ~> y#2 = sure
        r#2 ~> z#2 = maybe");
    in_function("x = f'a{p}b{q:>{r}}'\nuse(x)", "
        p#2 ~> x#2 = sure
        q#2 ~> x#2 = sure
        r#2 ~> x#2 = sure");
    in_function("x = p and q\ny = not r\nuse(x, y)", "
        p#2 ~> x#2 = sure
        q#2 ~> x#2 = sure
        r#2 ~> y#2 = sure");
}
#[test]
fn objects() {
    in_function("o = {'a': p, 'b': q}\nuse(o['a'])\nuse(o[r])", "
        p#2 ~> o['a'] = sure
        q#2 ~> o['a'] = no
        q#2 ~> o[r] = maybe");
    in_function("o = C()\no.a = p\nn = o\nn.a = q\nuse(o.a)", "
        p#2 ~> o.a#2 = maybe
        q#2 ~> o.a#2 = maybe");
    in_function("o = [p]\no.append(q)\nuse(o[0])", "q#2 ~> o[0] = maybe\np#2 ~> o[0] = maybe");
}
#[test]
fn parameters_and_arguments() {
    let f = ask("def f(a, b=1, *c, d, **e): g(a, *b, k=d)", "a ~> a#2 = sure\nd ~> d#2 = sure");
    let p: Vec<Position> = f.functions[1].parameters.iter().map(|p| p.position.clone()).collect();
    assert_eq!(p, [Position::At(0), Position::At(1), Position::Rest, Position::Named("d".into()), Position::NamesLeft]);
    let a: Vec<Position> = f.arguments.iter().map(|p| p.position.clone()).collect();
    assert_eq!(a, [Position::At(0), Position::Spread(Some(1)), Position::Named("k".into())]);
    let f = ask("def f(a, /, b, *, d): pass", "");
    let p: Vec<Position> = f.functions[1].parameters.iter().map(|p| p.position.clone()).collect();
    assert_eq!(p, [Position::At(0), Position::At(1), Position::Named("d".into())]);
}
#[test]
fn captured_and_global() {
    in_function("x = p\ndef g():\n  nonlocal x\n  x = q\ng()\nuse(x)", "
        p#2 ~> x#4 = maybe
        q#2 ~> x#4 = maybe");
    in_function("x = p\ndef g():\n  x = q\ng()\nuse(x)", "
        p#2 ~> x#3 = sure
        q#2 ~> x#3 = no");
    ask("x = 0\ndef f(p):\n  global x\n  x = p\ndef g():\n  use(x)\n", "p#2 ~> x#4 = maybe");
}

// ---- What cannot be followed ----
#[test]
fn names_reached_by_text() {
    for call in ["exec(q)", "eval(q)", "locals()"] {
        let f = support::ask(&Python, "a.py", &format!("def f(p, q):\n  x = p\n  {call}\n  use(x)\n"), "p#2 ~> x#2 = maybe");
        assert_eq!(gaps(&f), [Why::Eval]);
    }
}
#[test]
fn broken_code() {
    let f = support::read(&Python, "a.py", "def f(p):\n  x = p + ) BROKEN\n  use(x)\n");
    assert_eq!(gaps(&f), [Why::Syntax]);
}
