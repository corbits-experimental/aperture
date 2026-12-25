//! Questions about data and execution paths in small projects, answered by
//! both engines of the language.

use aperture_lib::model::*;
use aperture_lib::module_api::*;
use aperture_query::rules::Mode;
use aperture_query::vocabulary::{Setting, words};
use aperture_query::{ask, fast};
use std::sync::{Arc, Mutex};

type Work = Box<dyn FnOnce(&AnalysisContext) + Send>;
struct Lab(Mutex<Option<Work>>);
impl Analysis for Lab {
    fn manifest(&self) -> Manifest { Manifest::new("lab", "") }
    fn run(&self, cx: &AnalysisContext) -> Result<Report> { self.0.lock().unwrap().take().unwrap()(cx); Ok(Report::new("", Shape::Table { columns: vec![], rows: vec![] })) }
}
/// Each question with the ends it finds: `>` for certain ones, `?` for
/// possible ones.
fn check(files: &[(&str, &str)], asks: &[(&str, &[&str])]) {
    let d = tempfile::tempdir().unwrap();
    for (p, s) in files { let p = d.path().join(p); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, s).unwrap(); }
    let asks: Vec<(String, Vec<String>)> = asks.iter().map(|(q, w)| (q.to_string(), w.iter().map(|s| s.to_string()).collect())).collect();
    let bad = Arc::new(Mutex::new(vec![]));
    let out = bad.clone();
    let mut m = aperture_lib::modules();
    m.analyses.push(Arc::new(Lab(Mutex::new(Some(Box::new(move |cx| {
        let all = aperture_lib::query_words();
        let s = Setting::new(cx, 1000, 0, true).unwrap();
        let db = s.database(&all);
        for (query, mut want) in asks {
            let q = ask::read(&query, &words(&all), 0).unwrap_or_else(|e| panic!("{e}"));
            let mut quick = fast::run(&q.plan, &db).unwrap().rows;
            let rules = q.plan.rules(&|r| Ok(db.get(r)?.columns().len())).unwrap();
            let mut slow = rules.run(&db, Mode::New).unwrap();
            quick.sort(); slow.sort();
            assert_eq!(quick, slow, "the engines differ\n{query}\n{rules}");
            let name = |i: u32| s.made(i).map(|m| m.label).or_else(|| s.node(i).map(|n| n.name().to_string())).unwrap();
            let mut got: Vec<String> = quick.iter().map(|(r, sure)| format!("{} {}", if *sure { '>' } else { '?' }, name(*r.last().unwrap()))).collect();
            got.sort(); want.sort();
            if got != want { out.lock().unwrap().push(format!("{query}\ngot\n  {}\nwant\n  {}", got.join("\n  "), want.join("\n  "))); }
        }
    }))))));
    let ap = aperture_lib::Aperture::with(d.path(), aperture_lib::read_config(d.path()).unwrap(), m, aperture_lib::memory_stores(d.path())).unwrap();
    ap.refresh().unwrap();
    ap.analyze("lab", &Default::default()).unwrap();
    let bad = bad.lock().unwrap();
    assert!(bad.is_empty(), "{}", bad.join("\n\n"));
}

#[test]
fn values_go_into_calls_and_back_to_the_same_call() {
    check(&[
        ("src/a.ts", "import { same, twice } from './b';\nfunction first(req) { sink1(same(req.body)); }\nfunction second(req) { sink2(same('fixed')); }\nfunction third(req) { sink3(twice(req.body)); }\nfunction fourth(req) { sink4(twice('fixed')); }\n"),
        ("src/b.ts", "export function same(x) { return x; }\nexport function twice(x) { return same(same(x)); }\n"),
    ], &[
        ("find data path from `req.body` to `sink1($$$)`", &["> sink1(same(req.body))"]),
        // Another call of the same function gets nothing.
        ("find data path from `req.body` to `sink2($$$)`", &[]),
        ("find data path from `req.body` to `sink3($$$)`", &["> sink3(twice(req.body))"]),
        ("find data path from `req.body` to `sink4($$$)`", &[]),
        ("find data path from `'fixed'` to `sink4($$$)`", &["> sink4(twice('fixed'))"]),
        // What a function is given, and what it gives back.
        ("find data path from `req.body` to \"same\"", &["> same"]),
        ("find data path from \"same\" to `sink3($$$)`", &["> sink3(twice(req.body))"]),
        ("find data path from `req.body` to `sink1($$$)` avoiding \"same\"", &[]),
        ("find `sink1($$$)` s where data path from `req.body` to s", &["> sink1(same(req.body))"]),
        ("find `sink2($$$)` s where not data path from `req.body` to s", &["> sink2(same('fixed'))"]),
    ]);
}
#[test]
fn names_inside_objects_are_kept_apart() {
    check(&[
        ("src/a.ts", "import { run } from './b';\nfunction handle(req) { const box = { a: req.id, b: req.name }; run(box); }\n"),
        ("src/b.ts", "export function run(q) { one(q.a); two(q.b); all(q); }\n"),
    ], &[
        ("find data path from `req.id` to `one($$$)`", &["> one(q.a)"]),
        ("find data path from `req.id` to `two($$$)`", &[]),
        ("find data path from `req.name` to `two($$$)`", &["? two(q.b)"]),
        ("find data path from `req.name` to `all($$$)`", &["? all(q)"]),
    ]);
}
#[test]
fn what_nobody_knows_is_possible() {
    check(&[("src/a.ts", "function f(req) {\n  const t = req.text.mystery();\n  show(t);\n  const list = make();\n  list.keep(req.item);\n  save(list);\n  const n = Kit.wrap(req.item);\n  log(n);\n  other(1);\n}\n")], &[
        ("find data path from `req.text` to `show($$$)`", &["? show(t)"]),
        ("find data path from `req.item` to `save($$$)`", &["? save(list)"]),
        ("find data path from `req.item` to `log($$$)`", &["? log(n)"]),
        ("find data path from `req.item` to `other($$$)`", &[]),
        ("find data path from `req.item` to `log($$$)` avoiding `Kit.wrap($$$)`", &[]),
    ]);
}
#[test]
fn what_a_call_keeps_is_not_everywhere() {
    check(&[("src/a.ts", "function f(req, res) { const q = req.name; const rows = find(q); res.send(rows); seen(req); kept(res); }\n")], &[
        ("find data path from `find($$$)` to `seen($$$)`", &[]),
        ("find data path from `find($$$)` to `kept($$$)`", &["? kept(res)"]),
    ]);
}
#[test]
fn a_method_finds_what_another_one_left() {
    check(&[("src/a.ts", "export class Api {\n  token = '';\n  constructor(t: string) { this.token = t; }\n  auth() { return sign(this.token); }\n}\nexport class Other { token = ''; auth() { return never(this.token); } }\nexport class List { items = []; add(x) { this.items.push(x); } all() { return this.items; } }\nfunction put(l: List, req) { l.add(req.item); seen(l.all()); }\nfunction make(req) { return new Api(req.secret); }\n")], &[
        ("find data path from `req.secret` to `sign($$$)`", &["? sign(this.token)"]),
        ("find data path from `req.secret` to `never($$$)`", &[]),
        ("find data path from `req.item` to `seen($$$)`", &["? seen(l.all())"]),
    ]);
}
#[test]
fn functions_change_what_they_are_given() {
    check(&[("src/a.ts", "function fill(o, v) { o.name = v; }\nfunction f(req) { const x = {}; const y = {}; fill(x, req.body); fill(y, 1); one(x.name); two(y.name); }\n")], &[
        ("find data path from `req.body` to `one($$$)`", &["? one(x.name)"]),
        ("find data path from `req.body` to `two($$$)`", &[]),
    ]);
}
#[test]
fn exported_values_reach_other_files() {
    check(&[
        ("src/config.ts", "export const config = { secret: process.env.SECRET, port: 1 };\nexport const KEY = process.env.KEY;\n"),
        ("src/use.ts", "import { config, KEY } from './config';\nexport function go() { leak(config.secret); open(config.port); show(KEY); }\n"),
    ], &[
        ("find data path from `process.env.SECRET` to `leak($$$)`", &["? leak(config.secret)"]),
        ("find data path from `process.env.SECRET` to `open($$$)`", &[]),
        ("find data path from `process.env.KEY` to `show($$$)`", &["> show(KEY)"]),
    ]);
}
#[test]
fn paths_can_be_told_what_to_avoid() {
    check(&[("src/a.ts", "function f(req) {\n  let x = req.q;\n  if (req.safe) { x = escape(x); }\n  db.query(x);\n  const y = escape(req.p);\n  db.run(y);\n}\nfunction clean(v) { if (v.a) { return left(v); } return right(v); }\nfunction g(req) { db.get(clean(req.z)); }\n")], &[
        ("find data path from `req.q` to `db.query($$$)` avoiding `escape($$$)`", &["> db.query(x)"]),
        ("find data path from `req.p` to `db.run($$$)`", &["? db.run(y)"]),
        ("find data path from `req.p` to `db.run($$$)` avoiding `escape($$$)`", &[]),
        // Inside of a function that it goes through.
        ("find data path from `req.z` to `db.get($$$)` avoiding `left($$$)`", &["? db.get(clean(req.z))"]),
        ("find data path from `req.z` to `db.get($$$)` avoiding (calls c where c.name = \"left\" or c.name = \"right\")", &[]),
        ("find data path from `req.q` to $SQL of `db.query($SQL)`", &["> x"]),
    ]);
}
#[test]
fn a_path_can_stay_where_it_is() {
    check(&[("src/a.ts", "function f(p) { return g(p); }\nfunction g(q) { return q; }\n")], &[
        ("find data path from `g($$$)` to `g($$$)`", &["> g(p)"]),
        ("find data path from (parameters p where p.name = \"p\") to `g($$$)`", &["> g(p)"]),
    ]);
}
#[test]
fn execution_goes_through_branches_and_to_the_end() {
    check(&[("src/a.ts", "function f(l, a) {\n  l.lock();\n  if (a) { return 1; }\n  l.unlock();\n  return 2;\n}\nfunction g(l) {\n  l.lock();\n  work();\n  l.unlock();\n}\nfunction h(l, b) { if (b) { check(b); } use(b); }\n")], &[
        ("find `$L.lock()` x where execution path from x to exit avoiding `$_.unlock()`", &["> l.lock()"]),
        ("find functions f, `$_.lock()` x where x in f and execution path from x to `work()`", &["> l.lock()"]),
        ("find execution path from `check($$$)` to `use($$$)`", &["> use(b)"]),
        ("find execution path from `use($$$)` to `check($$$)`", &[]),
        ("find `use($X)` u where execution path from entry to u avoiding `check($_)`", &["> use(b)"]),
        ("find `work()` w where execution path from entry to w avoiding `$_.lock()`", &[]),
        // Not into other functions, and not to itself without a loop.
        ("find execution path from `work()` to `work()`", &[]),
    ]);
}
#[test]
fn loops_come_around() {
    check(&[("src/a.ts", "function f(xs) { for (const x of xs) { step(x); } done(); }\n")], &[
        ("find execution path from `step($$$)` to `step($$$)`", &["> step(x)"]),
        ("find execution path from `step($$$)` to `done()`", &["> done()"]),
        ("find execution path from `done()` to `step($$$)`", &[]),
    ]);
}
#[test]
fn other_languages_too() {
    check(&[
        ("a.py", "from b import same\n\ndef handle(req):\n    query(same(req.body))\n    query2(same(1))\n"),
        ("b.py", "def same(x):\n    return x\n"),
    ], &[
        ("find data path from `req.body` to `query($$$)`", &["> query(same(req.body))"]),
        ("find data path from `req.body` to `query2($$$)`", &[]),
    ]);
    check(&[("main.go", "package main\n\nfunc same(x string) string { return x }\n\nfunc handle(r Req) {\n\tquery(same(r.Body))\n\tother(same(\"a\"))\n}\n")], &[
        ("find data path from `r.Body` to `query($$$)`", &["> query(same(r.Body))"]),
        ("find data path from `r.Body` to `other($$$)`", &[]),
    ]);
    check(&[("src/lib.rs", "fn same(x: String) -> String { x }\npub fn handle(r: Req) { query(same(r.body)); other(same(one())); }\n")], &[
        ("find data path from `r.body` to `query($$$)`", &["> query(same(r.body))"]),
        ("find data path from `r.body` to `other($$$)`", &[]),
    ]);
}
#[test]
fn a_part_is_the_same_code_in_all_that_has_a_name() {
    check(&[("src/a.ts", "function f(a, b) {\n  a.lock();\n  b.lock();\n  b.unlock();\n}\nfunction g(m) {\n  m.of( 1,x ).lock();\n  m.of(1, x).unlock();\n}\nfunction use1() { const u = findUser(1); log(u.name); }\nfunction use2() { const v = findUser(1); if (v == null) { return; } log(v.name); }\nfunction s1(p) { save(p); }\nfunction s2(p, q) { validate(p); save(p); validate(q); save(p); save(r); }\nfunction swap(k, l) { pair(k, l); pair(l, k); pair(k, k); }\n")], &[
        ("find `$L.lock()` x where execution path from x to exit avoiding `$L.unlock()`", &["> a.lock()"]),
        ("find `$L.lock()` x where not execution path from x to `$L.unlock()`", &["> a.lock()"]),
        ("find `$X = findUser($$$)` c where execution path from c to `$X.$_` avoiding `$X == null`", &["> u = findUser(1)"]),
        ("find `save($X)` s where execution path from entry to s avoiding `validate($X)`", &["> save(p)", "> save(r)"]),
        // Of two parts both must be the same.
        ("find `pair($A, $B)` x, `pair($B, $A)` y where x != y", &["> pair(k, l)", "> pair(l, k)"]),
        // Named by its part, and used further in.
        ("find $A of `pair($A, $B)` x where count(`pair($A, $A)`) > 0", &["> k", "> k"]),
        ("find functions f where count(`$L.lock()` x where x in f and count(`$L.unlock()`) = 0) > 0", &["> f"]),
    ]);
}
/// What well-known calls do is known, in every language.
#[test]
fn models_say_what_a_call_does() {
    check(&[
        ("a.ts", "import p from 'node:path';\nimport { join as j } from 'path';\nfunction a(req) { text(req.x.trim().toUpperCase()); }\nfunction b(req) { const l = []; l.push(req.x); listed(l[0]); whole(l); size(l.indexOf(1)); }\nfunction c(req) { const l = [req.x]; l.push('y'); joined(l.join('')); }\nfunction d(req) { req.xs.map(v => { inside(v); return v; }).forEach(w => after(w)); }\nfunction e(req) { has(req.x.startsWith('a')); keys(Object.keys(req.x)); }\nfunction f(req) { file(p.join('d', req.x)); short(j('d', req.x)); }\nfunction g(req) { req.ps.then(r => { got(r); return 1; }).then(o => one(o)); }\nfunction h(req) { req.xs.forEach(each); }\nfunction each(v) { named(v); }\nfunction i(req) { json(JSON.stringify({ a: { b: req.x } })); }\nfunction k(req) { const o = { a: 1 }; o.has(req.x); mine(req.x); }\nfunction String(x) { return 1; }\nfunction m(req) { own(String(req.x)); }\n"),
        ("b.py", "import os.path\nfrom os.path import join as j\ndef a(req):\n    text(req.x.strip().lower())\n    file(os.path.join('d', req.x))\n    short(j('d', req.x))\n    l = []\n    l.append(req.x)\n    listed(l[0])\n    size(len(req.x))\n"),
        ("c.go", "package c\nimport (\n\"fmt\"\ns \"strings\"\n)\nfunc a(req R) {\n text(s.TrimSpace(req.x))\n form(fmt.Sprintf(\"%s\", req.x))\n has(s.Contains(req.x, \"a\"))\n}\n"),
        ("d.rs", "fn a(req: R) { text(req.x.trim().to_string()); let mut l = vec![]; l.push(req.x); listed(l[0]); has(req.x.is_empty()); }\n"),
    ], &[
        ("find data path from `req.x` to `text($$$)`", &["> text(req.x.trim().toUpperCase())", "> text(req.x.strip().lower())", "> text(s.TrimSpace(req.x))", "> text(req.x.trim().to_string())"]),
        ("find data path from `req.x` to `whole($$$)`", &["? whole(l)"]),
        ("find data path from `req.x` to `joined($$$)`", &["? joined(l.join(''))"]),
        ("find data path from `req.xs` to `inside($$$)`", &["> inside(v)"]),
        ("find data path from `req.xs` to `after($$$)`", &["> after(w)"]),
        // A function given by its name is entered too.
        ("find data path from `req.xs` to `named($$$)`", &["> named(v)"]),
        ("find data path from `req.x` to `has($$$)`", &[]),
        ("find data path from `req.x` to `keys($$$)`", &[]),
        ("find data path from `req.x` to `size($$$)`", &[]),
        ("find data path from `req.x` to `file($$$)`", &["> file(p.join('d', req.x))", "> file(os.path.join('d', req.x))"]),
        ("find data path from `req.x` to `short($$$)`", &["> short(j('d', req.x))", "> short(j('d', req.x))"]),
        ("find data path from `req.x` to `form($$$)`", &["> form(fmt.Sprintf(\"%s\", req.x))"]),
        ("find data path from `req.ps` to `got($$$)`", &["> got(r)"]),
        ("find data path from `req.ps` to `one($$$)`", &[]),
        ("find data path from `req.x` to `json($$$)`", &["> json(JSON.stringify({ a: { b: req.x } }))"]),
        // The project's own `String` is what counts, not the well-known one.
        ("find data path from `req.x` to `own($$$)`", &[]),
    ]);
}
/// `aperture.toml` adds models and replaces built-in ones.
#[test]
fn a_project_has_models_of_its_own() {
    let code = ("a.ts", "import { wrap } from 'kit';\nfunction a(req) { one(wrap(req.x)); two(req.x.trim()); three(esc(req.x)); }\n");
    check(&[code], &[("find data path from `req.x` to `one($$$)`", &["? one(wrap(req.x))"]), ("find data path from `req.x` to `two($$$)`", &["> two(req.x.trim())"]), ("find data path from `req.x` to `three($$$)`", &["? three(esc(req.x))"])]);
    check(&[code, ("aperture.toml", "[models]\ntypescript = \"\"\"\nkit.wrap($X): $X -> result.nope\nkit.wrap($X): $X -> result\n$S.trim(): none\nesc($_): none\n\"\"\"\n")], &[("find data path from `req.x` to `one($$$)`", &["> one(wrap(req.x))"]), ("find data path from `req.x` to `two($$$)`", &[]), ("find data path from `req.x` to `three($$$)`", &[])]);
}

#[test]
fn a_method_can_run_in_place_of_another() {
    check(&[
        ("a.ts", "interface N { go(m): void }\nclass E implements N { sent = []; go(m) { ts(m); this.sent.push(m); } }\nfunction cast(n: N, m) { n.go(m); }\nfunction a(req) { const e = new E(); cast(e, req.x); left(e.sent); }\n"),
        ("b.rs", "trait N { fn go(&self, m: S); }\nstruct E {}\nimpl N for E { fn go(&self, m: S) { rs(m); } }\nfn cast(n: &dyn N, m: S) { n.go(m); }\nfn a(req: R) { cast(&E {}, req.x); }\n"),
        // Go says nowhere what carries out what; having all the methods does.
        ("c/c.go", "package c\ntype N interface { Go(m string); Name() string }\ntype E struct {}\nfunc (e *E) Go(m string) { goes(m) }\nfunc (e *E) Name() string { return \"\" }\nfunc cast(n N, m string) { n.Go(m) }\nfunc a(req R) { cast(&E{}, req.x) }\n"),
        ("d.py", "class B:\n    def run(self, m):\n        self.go(m)\n    def go(self, m): pass\nclass E(B):\n    def go(self, m):\n        py(m)\ndef a(req):\n    E().run(req.x)\n"),
    ], &[
        ("find data path from `req.x` to `ts($$$)`", &["? ts(m)"]),
        ("find data path from `req.x` to `left($$$)`", &["? left(e.sent)"]),
        ("find data path from `req.x` to `rs($$$)`", &["? rs(m)"]),
        ("find data path from `req.x` to `goes($$$)`", &["? goes(m)"]),
        ("find data path from `req.x` to `py($$$)`", &["? py(m)"]),
    ]);
}

#[test]
fn parts_are_told_apart() {
    check(&[
        ("a.ts", "function fill(o, v) { o.db.x = v; }\nfunction a(req) { const db = {}, c = {}; fill({ db, c }, req.x); handed(db.x); other(c.x); wrong(db.y); }\nfunction b(req) { const m = new Map(); m.set('k', req.x); same(m.get('k')); differs(m.get('j')); }\n"),
        ("b.py", "class Job:\n    kind: str\n    text: str\nclass Late(Job):\n    when: int\ndef a(req):\n    j = Job('a', req.x)\n    field(j.text)\n    kind(j.kind)\n    l = Late('a', 'b', req.x)\n    when(l.when)\n    text(l.text)\n"),
        ("c.go", "package c\nfunc two(x string) (R, error) { r := R{U: x}; return r, nil }\nfunc a(req Q) { r, err := two(req.x); first(r.U); second(err) }\n"),
    ], &[
        ("find data path from `req.x` to `handed($$$)`", &["? handed(db.x)"]),
        ("find data path from `req.x` to `other($$$)`", &[]),
        ("find data path from `req.x` to `wrong($$$)`", &[]),
        ("find data path from `req.x` to `same($$$)`", &["? same(m.get('k'))"]),
        ("find data path from `req.x` to `differs($$$)`", &[]),
        ("find data path from `req.x` to `field($$$)`", &["? field(j.text)"]),
        ("find data path from `req.x` to `kind($$$)`", &[]),
        ("find data path from `req.x` to `when($$$)`", &["? when(l.when)"]),
        ("find data path from `req.x` to `text($$$)`", &[]),
        ("find data path from `req.x` to `first($$$)`", &["? first(r.U)"]),
        ("find data path from `req.x` to `second($$$)`", &[]),
    ]);
}

#[test]
fn stored_functions_are_called() {
    check(&[
        ("a.ts", "class Bus {\n  on = [];\n  add(f) { this.on.push(f); }\n  say(v) { for (const f of this.on) f(v); }\n}\nfunction a(req) { const b = new Bus(); b.add((m) => list(m)); b.say(req.x); }\nfunction run(o, v) { o.done(v); }\nfunction b(req) { run({ done: (m) => option(m), fail: (m) => other(m) }, req.x); }\nfunction c(req) { const f = (m) => m; const g = f; back(g(req.x)); }\nfunction never(m) { unused(m); }\nconst kept = [never];\n"),
        ("b.py", "ROUTES = []\ndef route(p):\n    def add(h):\n        ROUTES.append((p, h))\n        return h\n    return add\n@route('a')\ndef search(term):\n    routed(term)\ndef a(req):\n    for p, h in ROUTES:\n        h(req.x)\n"),
        ("d.py", "LOG = []\ndef audited(f):\n    def inner(*args):\n        LOG.append(args)\n        return f(*args)\n    return inner\n@audited\ndef login(u):\n    inside(u)\n    return u\ndef a(req):\n    given(login(req.x))\n    log(LOG)\n"),
        ("e.py", "from d import audited\n@audited\ndef far(u):\n    farther(u)\n"),
        ("f.py", "from e import far\ndef a(req):\n    far(req.y)\n"),
        ("c.go", "package c\nfunc a(req R) { table := map[string]func(string){\"k\": func(m string) { mapped(m) }}; table[\"k\"](req.x) }\n"),
    ], &[
        ("find data path from `req.x` to `list($$$)`", &["? list(m)"]),
        ("find data path from `req.x` to `option($$$)`", &["? option(m)"]),
        ("find data path from `req.x` to `other($$$)`", &[]),
        ("find data path from `req.x` to `back($$$)`", &["> back(g(req.x))"]),
        ("find data path from `req.x` to `unused($$$)`", &[]),
        ("find data path from `req.x` to `routed($$$)`", &["? routed(term)"]),
        ("find data path from `req.x` to `inside($$$)`", &["? inside(u)"]),
        ("find data path from `req.x` to `given($$$)`", &["? given(login(req.x))"]),
        ("find data path from `req.x` to `log($$$)`", &["? log(LOG)"]),
        ("find data path from `req.y` to `farther($$$)`", &["? farther(u)"]),
        ("find data path from `req.x` to `mapped($$$)`", &["? mapped(m)"]),
    ]);
}
#[test]
fn passed_on_arguments_keep_their_places() {
    check(&[
        ("a.py", "def w(f):\n    def inner(*args, **kw):\n        return f(*args, **kw)\n    return inner\n@w\ndef login(u, p=None):\n    user(u)\n    password(p)\n    return 'ok'\ndef a(req):\n    done(login('k', p=req.x))\n    login(req.y)\ndef b(*all):\n    login('z', *all)\ndef c(req):\n    b(req.z)\n"),
        // One of the functions that come to `f` is not known.
        ("b.go", "package b\nimport \"strings\"\nfunc each(in []string, f func(string) string) []string { var out []string; for _, v := range in { out = append(out, f(v)) }; return out }\nfunc a(req R) { upper(each(req.v, strings.ToUpper)); each(req.v, func(s string) string { return \"\" }) }\n"),
    ], &[
        ("find data path from `req.x` to `password($$$)`", &["? password(p)"]),
        ("find data path from `req.x` to `user($$$)`", &[]),
        ("find data path from `req.x` to `done($$$)`", &[]),
        ("find data path from `req.y` to `user($$$)`", &["? user(u)"]),
        ("find data path from `req.y` to `password($$$)`", &[]),
        ("find data path from `req.z` to `password($$$)`", &["? password(p)"]),
        ("find data path from `req.z` to `user($$$)`", &[]),
        ("find data path from `req.v` to `upper($$$)`", &["? upper(each(req.v, strings.ToUpper))"]),
    ]);
}
#[test]
fn functions_with_some_arguments_already() {
    check(&[
        ("a.py", "from functools import partial\nclass C:\n    def __init__(self):\n        self.seen = []\n        self.bad = []\n    def send(self, url, body):\n        to(url)\n        what(body)\n        self.seen.append(body)\ndef a(req):\n    c = C()\n    f = partial(c.send, req.x)\n    f(req.y)\n    seen(c.seen)\n    bad(c.bad)\n"),
        ("b.ts", "class B { l: any[] = []; add(f: any) { this.l.push(f); } say(v: any) { for (const f of this.l) f(v); } }\nclass D { hit(k: any, m: any) { key(k); hit(m); } on(b: B, req: any) { b.add(this.hit.bind(this, req.k)); b.say(req.v); } }\nfunction c(button: any, req: any) { button.bind('click', () => clicked(req.w)); }\n"),
    ], &[
        ("find data path from `req.x` to `to($$$)`", &["? to(url)"]),
        ("find data path from `req.x` to `what($$$)`", &[]),
        ("find data path from `req.y` to `what($$$)`", &["? what(body)"]),
        ("find data path from `req.y` to `to($$$)`", &[]),
        ("find data path from `req.y` to `seen($$$)`", &["? seen(c.seen)"]),
        ("find data path from `req.y` to `bad($$$)`", &[]),
        ("find data path from `req.k` to `key($$$)`", &["? key(k)"]),
        ("find data path from `req.k` to `hit($$$)`", &[]),
        ("find data path from `req.v` to `hit($$$)`", &["? hit(m)"]),
        ("find data path from `req.w` to `clicked($$$)`", &["> clicked(req.w)"]),
    ]);
}
#[test]
fn branches_that_exclude_each_other() {
    check(&[
        ("a.py", "def f(req, mode, flag):\n    v = 0\n    if mode == 'a':\n        v = req.x\n    if mode == 'b':\n        one(v)\n    if mode == 'a':\n        two(v)\n    if flag:\n        w = req.y\n    else:\n        w = 1\n    if not flag:\n        three(w)\n    if flag:\n        four(w)\n"),
        ("b.ts", "function pick(role: any, full: any, part: any) { if (role === Role.Admin) { return full; } return part; }\nfunction b(req: any) { five(pick(Role.Viewer, req.p, req.q)); six(pick(Role.Admin, req.p, req.q)); seven(pick(req.r, req.p, req.q)); }\n"),
        ("c.ts", "function g(req: any, mode: any) { let v: any = 0; if (mode === 'a') { v = req.c; } mode = next(); if (mode === 'b') { eight(v); } }\n"),
        ("d.rs", "fn choose(role: &Role, full: String, part: String) -> String { match role { Role::Admin => full, Role::Viewer => part } }\nfn d(req: Req) { nine(choose(&Role::Viewer, req.s, req.t)); }\n"),
    ], &[
        ("find data path from `req.x` to `one($$$)`", &[]),
        ("find data path from `req.x` to `two($$$)`", &["> two(v)"]),
        ("find data path from `req.y` to `three($$$)`", &[]),
        ("find data path from `req.y` to `four($$$)`", &["> four(w)"]),
        ("find data path from `req.p` to `five($$$)`", &[]),
        ("find data path from `req.p` to `six($$$)`", &["> six(pick(Role.Admin, req.p, req.q))"]),
        ("find data path from `req.p` to `seven($$$)`", &["> seven(pick(req.r, req.p, req.q))"]),
        ("find data path from `req.c` to `eight($$$)`", &["> eight(v)"]),
        ("find data path from `req.s` to `nine($$$)`", &[]),
        ("find data path from `req.t` to `nine($$$)`", &["> nine(choose(&Role::Viewer, req.s, req.t))"]),
    ]);
}
/// A condition may look the same and still have another answer.
#[test]
fn branches_that_only_seem_to_exclude_each_other() {
    check(&[
        ("a.ts", "class Box { v: any; go(on: any, x: any) { if (on) { this.v = x; } else { m1(this.v); } } }\nfunction a(req: any) { const b = new Box(); b.go(true, req.a); b.go(false, 0); }\n"),
        ("b.py", "def b(req, xs):\n    v = 0\n    if xs:\n        v = req.b\n    xs.clear()\n    if not xs:\n        m2(v)\n"),
        ("c.py", "def c(req, xs):\n    v = 0\n    for x in xs:\n        if x == 'a':\n            v = req.c\n        if x == 'b':\n            m3(v)\n"),
        ("d.ts", "function d(req: any, on: any) { let v: any = 0; const flip = () => { on = !on; }; if (on) { v = req.d; } flip(); if (!on) { m4(v); } }\n"),
        ("e.ts", "let last: any;\nfunction e(on: any, x: any) { if (on) { last = x; } else { m5(last); } }\nfunction e2(req: any) { e(true, req.e); e(false, 0); }\n"),
        ("f.py", "def f(on, x):\n    if on:\n        return f(False, x)\n    m6(x)\ndef f2(req):\n    f(True, req.f)\n"),
        ("g.ts", "function g(kind: any, x: any) { if (kind === 1) { m7(x); } }\nfunction g2(req: any) { g(true, req.g); const k = pickOne(); g(k, req.h); }\n"),
        ("h.go", "package h\nfunc h(req Req, on bool) {\n\tv := 0\n\tp := &on\n\tif on {\n\t\tv = req.i\n\t}\n\t*p = false\n\tif !on {\n\t\tm8(v)\n\t}\n}\n"),
        ("i.py", "def i(mode='a', x=None):\n    if mode == 'b':\n        m9(x)\ndef i2(req, **more):\n    i(x=req.j, **more)\n    i(x=req.k)\n"),
        ("j.ts", "const box: any = {};\nfunction j(on: any, x: any) { if (on) { box.v = x; } else { n1(box.v); } }\nfunction j2(req: any) { j(true, req.l); j(false, 0); }\n"),
        ("k.ts", "class Pad { v: any; go(on: any, req: any) { if (on) { this.v = req.m; this.go(false, req); } else { n2(this.v); } } }\n"),
        ("l.ts", "function l(on: any, req: any, x: any) { if (on) { l(false, req, req.n); } else { n3(x); } }\n"),
        ("m.py", "def m(req, on):\n    v = 0\n    try:\n        if on:\n            v = req.o\n        risky()\n    except E:\n        pass\n    while more():\n        on = step()\n        if not on:\n            n4(v)\n"),
        ("n.py", "def n(req):\n    v = 0\n    while True:\n        on = step()\n        if on:\n            v = req.q\n        else:\n            n5(v)\n"),
    ], &[
        ("find data path from `req.l` to `n1($$$)`", &["? n1(box.v)"]),
        ("find data path from `req.m` to `n2($$$)`", &["> n2(this.v)"]),
        ("find data path from `req.n` to `n3($$$)`", &["> n3(x)"]),
        ("find data path from `req.o` to `n4($$$)`", &["> n4(v)"]),
        ("find data path from `req.q` to `n5($$$)`", &["> n5(v)"]),
        ("find data path from `req.a` to `m1($$$)`", &["? m1(this.v)"]),
        ("find data path from `req.b` to `m2($$$)`", &["> m2(v)"]),
        ("find data path from `req.c` to `m3($$$)`", &["> m3(v)"]),
        ("find data path from `req.d` to `m4($$$)`", &["> m4(v)"]),
        ("find data path from `req.e` to `m5($$$)`", &["? m5(last)"]),
        ("find data path from `req.f` to `m6($$$)`", &["> m6(x)"]),
        ("find data path from `req.g` to `m7($$$)`", &["> m7(x)"]),
        ("find data path from `req.h` to `m7($$$)`", &["> m7(x)"]),
        ("find data path from `req.i` to `m8($$$)`", &["> m8(v)"]),
        ("find data path from `req.j` to `m9($$$)`", &["> m9(x)"]),
        ("find data path from `req.k` to `m9($$$)`", &[]),
    ]);
}
#[test]
fn execution_takes_one_side() {
    check(&[
        ("a.py", "def f(on):\n    if on:\n        o1()\n    if not on:\n        o2()\n    if on:\n        o3()\n"),
        ("b.py", "def g():\n    for x in xs():\n        if x:\n            p1()\n        else:\n            p2()\n"),
    ], &[
        ("find execution path from `o1()` to `o2()`", &[]),
        ("find execution path from `o1()` to `o3()`", &["> o3()"]),
        ("find execution path from `p1()` to `p2()`", &["> p2()"]),
    ]);
}
#[test]
fn functions_made_ready_twice() {
    check(&[
        ("a.py", "from functools import partial\ndef f(a, b, c):\n    one(a)\n    two(b)\n    three(c)\ndef a(req):\n    g = partial(f, req.x)\n    h = partial(g, req.y)\n    h(req.z)\n    partial(partial(f, req.p), req.q)(req.r)\n"),
        ("b.ts", "class A { v: any; go(k: any, m: any) { first(k); second(m); self(this.v); } }\nfunction b(req: any) { const o = new A(); o.v = req.o; const p = { v: req.w }; const f = o.go.bind(o, req.k).bind(p, req.m); f(); }\n"),
    ], &[
        ("find data path from `req.x` to `one($$$)`", &["? one(a)"]),
        ("find data path from `req.y` to `one($$$)`", &[]),
        ("find data path from `req.y` to `two($$$)`", &["? two(b)"]),
        ("find data path from `req.z` to `three($$$)`", &["? three(c)"]),
        ("find data path from `req.z` to `two($$$)`", &[]),
        ("find data path from `req.p` to `one($$$)`", &["? one(a)"]),
        ("find data path from `req.q` to `two($$$)`", &["? two(b)"]),
        ("find data path from `req.r` to `three($$$)`", &["? three(c)"]),
        ("find data path from `req.r` to `two($$$)`", &[]),
        ("find data path from `req.k` to `first($$$)`", &["? first(k)"]),
        ("find data path from `req.m` to `second($$$)`", &["? second(m)"]),
        ("find data path from `req.m` to `first($$$)`", &[]),
        ("find data path from `req.o` to `self($$$)`", &["? self(this.v)"]),
        ("find data path from `req.w` to `self($$$)`", &[]),
    ]);
}
#[test]
fn filled_in_one_file_and_read_in_another() {
    check(&[
        ("d.py", "LOG = []\nSTATE = {}\ndef add(x):\n    LOG.append(x)\ndef put(x):\n    STATE['k'] = x\n"),
        ("m.py", "from d import LOG, STATE, add, put\nimport d\ndef a(req):\n    add(req.x)\n    put(req.y)\nlog(LOG)\nwhole(d.LOG)\nkey(STATE['k'])\nother(STATE['j'])\n"),
        ("a.ts", "export const list: any[] = [];\nexport let last: any = '';\nexport function add(x: any) { list.push(x); last = x; }\n"),
        ("b.ts", "import { list, last, add } from './a';\nfunction b(req: any) { add(req.z); }\nitems(list);\nlatest(last);\n"),
    ], &[
        ("find data path from `req.x` to `log($$$)`", &["? log(LOG)"]),
        ("find data path from `req.x` to `whole($$$)`", &["? whole(d.LOG)"]),
        ("find data path from `req.x` to `key($$$)`", &[]),
        ("find data path from `req.y` to `key($$$)`", &["? key(STATE['k'])"]),
        ("find data path from `req.y` to `other($$$)`", &[]),
        ("find data path from `req.z` to `items($$$)`", &["? items(list)"]),
        ("find data path from `req.z` to `latest($$$)`", &["? latest(last)"]),
    ]);
}
#[test]
fn keys_that_the_caller_says_are_kept_apart() {
    check(&[
        ("src/a.ts", "class Cache {\n  items = new Map();\n  put(key: string, v: string) { this.items.set(key, v); }\n  get(area: string, key: string) { return this.items.get(`${area}.${key}`); }\n}\nfunction f(req) { const c = new Cache(); c.put('user.name', req.name); one(c.get('user', 'name')); two(c.get('user', 'age')); three(c.get('user', req.key)); }\n"),
        ("src/b.py", "def put(d, key, v):\n    d[key] = v\ndef g(req):\n    d = {}\n    put(d, 'a', req.item)\n    four(d['a'])\n    five(d['b'])\n    k = 'a' if req.x else 'b'\n    six(d[k])\n"),
    ], &[
        ("find data path from `req.name` to `one($$$)`", &["? one(c.get('user', 'name'))"]),
        ("find data path from `req.name` to `two($$$)`", &[]),
        ("find data path from `req.name` to `three($$$)`", &["? three(c.get('user', req.key))"]),
        ("find data path from `req.item` to `four($$$)`", &["? four(d['a'])"]),
        ("find data path from `req.item` to `five($$$)`", &[]),
        ("find data path from `req.item` to `six($$$)`", &["? six(d[k])"]),
    ]);
}
#[test]
fn what_a_call_surely_replaces_is_gone() {
    check(&[
        ("src/a.ts", "class Order {\n  card = '';\n  pay(c) { this.card = c; }\n  ship() { this.card = ''; }\n  maybe(x) { if (x) { this.card = ''; } }\n  both() { this.ship(); }\n  early(x) { if (x) return; this.card = ''; }\n}\nfunction f(req) { const o = new Order(); o.pay(req.a); one(o.card); o.maybe(1); two(o.card); o.early(req); three(o.card); o.both(); four(o.card); }\nfunction g(req) { const m = new Map(); m.set('k', req.b); m.set('k', 'x'); five(m.get('k')); m.set('k', req.b); m.delete('j'); six(m.get('k')); m.clear(); seven(m.get('k')); }\nfunction h(req, p) { const o = new Order(); o.pay(req.c); try { o.ship(); } catch { eight(o.card); } }\n"),
    ], &[
        ("find data path from `req.a` to `one($$$)`", &["? one(o.card)"]),
        ("find data path from `req.a` to `two($$$)`", &["? two(o.card)"]),
        ("find data path from `req.a` to `three($$$)`", &["? three(o.card)"]),
        ("find data path from `req.a` to `four($$$)`", &[]),
        ("find data path from `req.b` to `five($$$)`", &[]),
        ("find data path from `req.b` to `six($$$)`", &["? six(m.get('k'))"]),
        ("find data path from `req.b` to `seven($$$)`", &[]),
        ("find data path from `req.c` to `eight($$$)`", &["? eight(o.card)"]),
    ]);
}
#[test]
fn a_method_is_that_of_the_class_its_object_was_made_of() {
    check(&[
        ("src/a.py", "class Note:\n    def __init__(self, body):\n        self.body = body\n    def content(self):\n        return self.body\n    def render(self):\n        return self.content()\nclass Hidden(Note):\n    def content(self):\n        return 'hidden'\nclass Deep(Hidden):\n    pass\ndef f(req):\n    a = Note(req.a)\n    one(a.render())\n    b = Deep(req.a)\n    two(b.render())\ndef g(req, some):\n    c = Note(req.b)\n    if some:\n        c = Hidden(req.b)\n    three(c.render())\ndef h(req):\n    return Note(req.c)\ndef use(n: Note):\n    four(n.render())\n"),
    ], &[
        ("find data path from `req.a` to `one($$$)`", &["? one(a.render())"]),
        ("find data path from `req.a` to `two($$$)`", &[]),
        ("find data path from `req.b` to `three($$$)`", &["? three(c.render())"]),
        // Who gets the object is not known, so it may come here.
        ("find data path from `req.c` to `four($$$)`", &["? four(n.render())"]),
    ]);
}
#[test]
fn a_chain_of_calls_changes_only_its_own_object() {
    check(&[("src/a.ts", "class Query {\n  params = [];\n  from(t) { return this; }\n  where(v) { this.params.push(v); return this; }\n}\nfunction f(req) { const a = new Query().from('x').where(req.a); const b = new Query().from('y').where('b'); one(a.params); two(b.params); const c = new Query(); c.from('z').where(req.a); three(c.params); }\n")], &[
        ("find data path from `req.a` to `one($$$)`", &["? one(a.params)"]),
        ("find data path from `req.a` to `two($$$)`", &[]),
        ("find data path from `req.a` to `three($$$)`", &["? three(c.params)"]),
    ]);
}
#[test]
fn several_at_once_stay_in_order() {
    check(&[
        ("src/a.ts", "async function f(req) { const [a, b] = await Promise.all([load(req.a), load(2)]); one(a); two(b); const back = JSON.parse(JSON.stringify({ x: req.b, y: 1 })); three(back.x); four(back.y); }\nfunction load(x) { return Promise.resolve(x); }\n"),
        ("src/b.py", "import asyncio\nasync def load(x):\n    return x\nasync def f(req):\n    a, b = await asyncio.gather(load(req.a), load(2))\n    five(a)\n    six(b)\nclass P:\n    x: str\n    y: str\n    @classmethod\n    def read(cls, d):\n        return cls(x=d['x'], y=d['y'])\ndef g(req):\n    p = P.read({'x': req.c, 'y': 1})\n    seven(p.x)\n    eight(p.y)\n"),
    ], &[
        ("find data path from `req.a` to `one($$$)`", &["? one(a)"]),
        ("find data path from `req.a` to `two($$$)`", &[]),
        ("find data path from `req.b` to `three($$$)`", &["? three(back.x)"]),
        ("find data path from `req.b` to `four($$$)`", &[]),
        ("find data path from `req.a` to `five($$$)`", &["? five(a)"]),
        ("find data path from `req.a` to `six($$$)`", &[]),
        ("find data path from `req.c` to `seven($$$)`", &["? seven(p.x)"]),
        ("find data path from `req.c` to `eight($$$)`", &[]),
    ]);
}
#[test]
fn branches_on_fields_and_lists_that_exclude_each_other() {
    check(&[
        ("src/a.ts", "function f(req, user) {\n  let x = 'none';\n  if (user.admin) x = req.a;\n  if (!user.admin) one(x);\n  if (user.admin) two(x);\n}\nfunction g(req, user) {\n  let x = 'none';\n  if (user.admin) x = req.a;\n  reload(user);\n  if (!user.admin) three(x);\n}\nfunction h(req, mode) {\n  let x = '';\n  if (['a', 'b'].includes(mode)) x = req.b;\n  if (mode === 'c') four(x);\n  if (mode === 'b') five(x);\n}\nfunction run(v, opts) { if (opts.show) six(v); return v; }\nfunction k(req) { run(req.c, { show: false }); run(req.d, { show: true }); run(req.e, {}); const o = { show: false }; o.show = req.x; run(req.f, o); }\n"),
        ("src/b.py", "def f(req, mode):\n    x = None\n    if mode in ('a', 'b'):\n        x = req.b\n    if mode not in ('a', 'b', 'c'):\n        seven(x)\n    if mode not in ('a', 'c'):\n        eight(x)\n"),
    ], &[
        ("find data path from `req.a` to `one($$$)`", &[]),
        ("find data path from `req.a` to `two($$$)`", &["> two(x)"]),
        ("find data path from `req.a` to `three($$$)`", &["> three(x)"]),
        ("find data path from `req.b` to `four($$$)`", &[]),
        ("find data path from `req.b` to `five($$$)`", &["> five(x)"]),
        ("find data path from `req.c` to `six($$$)`", &[]),
        ("find data path from `req.d` to `six($$$)`", &["> six(v)"]),
        ("find data path from `req.f` to `six($$$)`", &["> six(v)"]),
        ("find data path from `req.b` to `seven($$$)`", &[]),
        ("find data path from `req.b` to `eight($$$)`", &["> eight(x)"]),
    ]);
}
#[test]
fn a_value_that_had_to_pass_a_test_is_not_certain() {
    check(&[
        ("src/a.ts", "function clean(x) { return /^[a-z]+$/.test(x) ? x : ''; }\nfunction f(req) { one(clean(req.a)); const r = req.b; if (!ROLES.includes(r)) return; two(r); }\nfunction g(req) { const r = req.b; if (/x/.test(r)) log(1); three(r); if (r.length) four(r); }\n"),
        ("src/b.py", "def f(req):\n    n = req.n\n    if n.isdigit():\n        five(n)\n    six(n)\n"),
    ], &[
        ("find data path from `req.a` to `one($$$)`", &["? one(clean(req.a))"]),
        ("find data path from `req.b` to `two($$$)`", &["? two(r)"]),
        ("find data path from `req.b` to `three($$$)`", &["> three(r)"]),
        ("find data path from `req.b` to `four($$$)`", &["> four(r)"]),
        ("find data path from `req.n` to `five($$$)`", &["? five(n)"]),
        ("find data path from `req.n` to `six($$$)`", &["> six(n)"]),
    ]);
}
#[test]
fn an_option_that_may_have_changed_says_nothing() {
    check(&[("src/a.ts", "function run(v, opts) { fill(opts); if (opts.show) one(v); }\nfunction fill(o) { o.show = true; }\nfunction show(v, opts) { if (opts.show) two(v); }\nfunction f(req) { run(req.a, { show: false }); const o = { show: false }; while (more()) { show(req.b, o); o.show = req.x; } show(req.c, { show: false }); const p = { show: false }; const q = p; q.show = req.x; show(req.d, p); }\n")], &[
        ("find data path from `req.a` to `one($$$)`", &["> one(v)"]),
        ("find data path from `req.b` to `two($$$)`", &["> two(v)"]),
        ("find data path from `req.c` to `two($$$)`", &[]),
        ("find data path from `req.d` to `two($$$)`", &["> two(v)"]),
    ]);
}
#[test]
fn a_constructor_that_another_one_runs_makes_no_object() {
    check(&[
        ("src/a.py", "class Base:\n    def __init__(self, fp):\n        self.fp = fp\n    def show(self):\n        return one(self.fp)\nclass Sub(Base):\n    def __init__(self, req):\n        super().__init__(req.a)"),
        ("src/b.ts", "class Base { constructor(fp) { this.fp = fp; } show() { return two(this.fp); } }\nclass Sub extends Base { constructor(req) { super(req.c); } }\n"),
    ], &[
        ("find data path from `req.a` to `one($$$)`", &["? one(self.fp)"]),
        ("find data path from `req.c` to `two($$$)`", &["? two(this.fp)"]),
    ]);
}
#[test]
fn a_value_that_is_taken_out_whole_is_gone() {
    check(&[("src/lib.rs", "fn f(req: Req) { let mut a = req.a; one(&a); a.clear(); two(&a); let mut b = req.b; let c = std::mem::take(&mut b); three(&b); four(&c); }\n")], &[
        ("find data path from `req.a` to `one($$$)`", &["> one(&a)"]),
        ("find data path from `req.a` to `two($$$)`", &[]),
        ("find data path from `req.b` to `three($$$)`", &[]),
        ("find data path from `req.b` to `four($$$)`", &["? four(&c)"]),
    ]);
}
