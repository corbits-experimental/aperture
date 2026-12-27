//! Types as a language writes them, brought to one spelling for all:
//!
//! `a/Store<X,Y>`  a type by its path, with what it is made for
//! `(A,B)`         several in a row
//! `fn(A,B)R`      a function
//! `A|B`           one of them, or all at once
//! `$T<Bound>`     what the type around is made for
//! `{7}`           an object whose parts are written in definition 7
//! `'a/b`          the type of what `b` in `a` holds
//! `?`             not known

/// How the brackets of a language are meant.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum Dialect { #[default] Rust, TypeScript, Python, Go }

/// What a written type cannot say alone.
pub(super) struct Around<'a> {
    pub dialect: Dialect,
    /// The definition whose text it is in.
    pub def: Option<u32>,
    /// A name that stands for any type, with its bound: `T: Store`.
    pub any: &'a dyn Fn(&str) -> Option<Option<String>>,
    /// See `Types::untold`.
    pub untold: &'static [&'static str],
}

/// None if nothing is known of it.
pub(super) fn written(t: &str, a: &Around) -> Option<String> {
    let s = one(t.trim_start_matches([':', ' ', '\n']), a, 0);
    (!matches!(s.as_str(), "?" | "" | "()")).then_some(s)
}

const UNKNOWN: &str = "?";
const NOTHING: &[&str] = &["null", "undefined", "None", "never", "void", "nil", "NoneType"];
const BEFORE: &[&str] = &["mut", "dyn", "impl", "readonly", "const", "unsafe", "ref", "unique", "asserts", "abstract", "extern", "async"];

fn one(t: &str, a: &Around, depth: u8) -> String {
    let t = t.trim();
    if depth > 6 || t.is_empty() { return UNKNOWN.into(); }
    // `A extends B ? C : D` depends on what it is used for.
    if a.dialect == Dialect::TypeScript && !split(t, '?').1.is_empty() && t.contains(" extends ") { return UNKNOWN.into(); }
    let arrow = a.dialect == Dialect::TypeScript && find(t, "=>").is_some();
    if !arrow {
        let by = if a.dialect == Dialect::Rust { '+' } else { '|' };
        let mut all = pieces(t, by);
        if a.dialect == Dialect::TypeScript { all = all.into_iter().flat_map(|p| pieces(p, '&')).collect(); }
        if all.len() > 1 {
            let mut out: Vec<String> = vec![];
            for p in all.into_iter().map(str::trim).filter(|p| !p.is_empty() && !NOTHING.contains(p) && !p.starts_with(['\'', '"', '`']) && !p.starts_with(|c: char| c.is_ascii_digit())) {
                let s = one(p, a, depth + 1);
                if s != UNKNOWN && !out.contains(&s) { out.push(s); }
                // `Store + Send`: the first one says what it is.
                if a.dialect == Dialect::Rust || out.len() == 12 { break; }
            }
            return if out.is_empty() { UNKNOWN.into() } else { out.join("|") };
        }
    }
    single(t, a, depth)
}

fn single(t: &str, a: &Around, depth: u8) -> String {
    let mut t = t.trim();
    let next = |t: &str| one(t, a, depth + 1);
    let list = |t: &str| format!("List<{}>", next(t));
    loop {
        let was = t;
        t = t.trim_start_matches(['&', '*', ' ', '\n', '|']);
        if let Some(r) = t.strip_prefix("...").or_else(|| t.strip_prefix("<-")).or_else(|| t.strip_prefix("->")) { t = r; }
        if a.dialect == Dialect::Rust && t.starts_with('\'') { t = t.trim_start_matches(|c: char| c == '\'' || c.is_alphanumeric() || c == '_'); }
        if let Some(r) = t.strip_prefix("for<") { t = &r[r.find('>').map_or(0, |i| i + 1)..]; }
        for w in BEFORE { if let Some(r) = t.strip_prefix(w) && r.starts_with([' ', '\n']) { t = r; } }
        if t == was { break; }
    }
    if a.dialect == Dialect::Python { t = t.trim_matches(['"', '\'']); }
    match t.chars().next() {
        None => return UNKNOWN.into(),
        Some('[') => {
            let (inner, rest) = bracket(t);
            return match a.dialect {
                Dialect::Go if !rest.trim().is_empty() => list(rest),
                Dialect::TypeScript => suffix(row(inner, a, depth), rest, a, depth),
                Dialect::Python => row(inner, a, depth),
                _ => list(split(inner, ';').0),
            };
        }
        Some('{') => { let (_, rest) = bracket(t); return match a.def { Some(d) => suffix(format!("{{{d}}}"), rest, a, depth), None => UNKNOWN.into() }; }
        Some('(') => {
            let (inner, rest) = bracket(t);
            if let Some(r) = rest.trim_start().strip_prefix("=>") { return function(inner, r, a, depth); }
            let all = pieces(inner, ',').into_iter().filter(|p| !p.trim().is_empty()).count();
            let s = if all == 1 && !inner.trim_end().ends_with(',') { next(last_word(inner, a)) } else { row(inner, a, depth) };
            return suffix(s, rest, a, depth);
        }
        Some(c) if !(c.is_alphabetic() || matches!(c, '_' | '$')) => return UNKNOWN.into(),
        _ => {}
    }
    if a.dialect == Dialect::TypeScript {
        if let Some(r) = t.strip_prefix("typeof ") { return format!("'{}", r.trim().split('.').collect::<Vec<_>>().join("/")); }
        if t.starts_with("keyof ") || t.starts_with("infer ") { return UNKNOWN.into(); }
        if t.contains(" is ") && find(t, " is ").is_some() { return UNKNOWN.into(); }
        // `<T>(x: T) => T`, `new () => T`.
        if let Some(r) = t.strip_prefix("new ") { return next(r); }
    }
    let n = t.find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$' | '.' | ':'))).unwrap_or(t.len());
    let (head, rest) = (t[..n].trim_end_matches(':'), t[n..].trim_start());
    // `x: Store` among parameters and named results.
    if let Some((_, r)) = head.split_once(": ") { return next(r); }
    if matches!(head, "fn" | "Fn" | "FnMut" | "FnOnce" | "func") && rest.starts_with('(') {
        let (inner, r) = bracket(rest);
        return function(inner, r, a, depth);
    }
    // Its parts are written in the definition around.
    if matches!(head, "struct" | "interface") && a.dialect == Dialect::Go && rest.starts_with('{') && !bracket(rest).0.trim().is_empty() { return a.def.map_or(UNKNOWN.into(), |d| format!("{{{d}}}")); }
    if head == "chan" && a.dialect == Dialect::Go { return format!("chan<{}>", next(rest.trim_start_matches("<-"))); }
    if head == "map" && a.dialect == Dialect::Go && rest.starts_with('[') { let (k, v) = bracket(rest); return format!("map<{},{}>", next(k), next(v)); }
    // `tuple[A, B]`, but `tuple[A, ...]` is a list.
    if matches!(head, "tuple" | "Tuple" | "typing.Tuple") && rest.starts_with('[') {
        let (inner, _) = bracket(rest);
        return match inner.trim_end().strip_suffix("...") { Some(one) => list(one.trim_end().trim_end_matches(',')), None => row(inner, a, depth) };
    }
    if head == "Callable" && rest.starts_with('[') {
        let (inner, _) = bracket(rest);
        let v = pieces(inner, ',');
        return match v[..] { [p, r] => function(p.trim().trim_start_matches('[').trim_end_matches(']'), r, a, depth), _ => UNKNOWN.into() };
    }
    if head.is_empty() || NOTHING.contains(&head) { return UNKNOWN.into(); }
    if a.untold.contains(&head) { return UNKNOWN.into(); }
    if let Some(bound) = (a.any)(head) { let b = bound.map(|b| format!("<{b}>")).unwrap_or_default(); return suffix(format!("${head}{b}"), rest, a, depth); }
    let mut out: String = head.split([':', '.']).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("/");
    let mut rest = rest;
    let open = if matches!(a.dialect, Dialect::Rust | Dialect::TypeScript) { '<' } else { '[' };
    if rest.starts_with(open) {
        let (inner, r) = bracket(rest);
        let args: Vec<String> = pieces(inner, ',').into_iter().map(str::trim).filter(|p| !p.is_empty() && !(a.dialect == Dialect::Rust && p.starts_with('\'') && !p.contains(' ')))
            // `Iterator<Item = X>` and `Output = X` name what they are for.
            .map(|p| next(Some(split(p, '=').1).filter(|r| a.dialect == Dialect::Rust && !r.is_empty() && !r.starts_with('>')).unwrap_or(p))).collect();
        if !args.is_empty() { out = format!("{out}<{}>", args.join(",")); }
        rest = r;
        // `Outer<T>::Inner`.
        if let Some(r) = rest.strip_prefix("::") { let n = r.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(r.len()); return format!("At<{out},{}>", &r[..n]); }
    }
    suffix(out, rest, a, depth)
}
/// `Store[]`, `Store["key"]`.
fn suffix(mut s: String, rest: &str, a: &Around, _depth: u8) -> String {
    if a.dialect != Dialect::TypeScript { return s; }
    let mut rest = rest.trim_start();
    while rest.starts_with('[') {
        let (inner, r) = bracket(rest);
        let k = inner.trim();
        s = if k.is_empty() { format!("List<{s}>") } else if k == "number" { format!("At<{s},[]>") } else if let Some(k) = k.strip_prefix(['"', '\'']) { format!("At<{s},{}>", k.trim_end_matches(['"', '\''])) } else { return UNKNOWN.into() };
        rest = r.trim_start();
    }
    s
}
fn row(inner: &str, a: &Around, depth: u8) -> String {
    let v: Vec<String> = pieces(inner, ',').into_iter().map(str::trim).filter(|p| !p.is_empty()).map(|p| one(last_word(p, a), a, depth + 1)).collect();
    format!("({})", v.join(","))
}
fn function(inner: &str, result: &str, a: &Around, depth: u8) -> String {
    let result = result.trim().trim_start_matches("->").trim();
    let r = if result.is_empty() { UNKNOWN.into() } else { one(result, a, depth + 1) };
    format!("fn{}{r}", row(inner, a, depth))
}
/// The type in `store *Store` and `store?: Store`.
fn last_word<'t>(p: &'t str, a: &Around) -> &'t str {
    let p = p.trim();
    match a.dialect {
        Dialect::TypeScript | Dialect::Rust => {
            let n = p.find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$' | '.' | '?'))).unwrap_or(p.len());
            let after = p[n..].trim_start();
            if after.starts_with(':') && !after.starts_with("::") { after[1..].trim() } else if p.starts_with(['{', '[']) && a.dialect == Dialect::TypeScript { let (_, r) = bracket(p); r.trim_start().strip_prefix(':').unwrap_or(p) } else { p }
        }
        Dialect::Go => { let n = p.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(p.len()); if n > 0 && p[n..].starts_with(' ') && !matches!(&p[..n], "chan" | "func" | "struct" | "interface") { p[n..].trim() } else { p } }
        Dialect::Python => p,
    }
}

/// What is in the bracket that `t` starts with, and what follows it.
fn bracket(t: &str) -> (&str, &str) {
    let mut open = 0;
    let mut last = ' ';
    for (i, c) in t.char_indices() {
        match c { '<' | '(' | '[' | '{' => open += 1, '>' if matches!(last, '-' | '=') => {} '>' | ')' | ']' | '}' => { open -= 1; if open == 0 { return (&t[1..i], &t[i + 1..]); } } _ => {} }
        last = c;
    }
    (t.get(1..).unwrap_or(""), "")
}
/// Split where no bracket is open.
pub(super) fn pieces(t: &str, by: char) -> Vec<&str> {
    let (mut out, mut from, mut open, mut last) = (vec![], 0, 0, ' ');
    for (i, c) in t.char_indices() {
        match c { '<' | '(' | '[' | '{' => open += 1, '>' if matches!(last, '-' | '=') => {} '>' | ')' | ']' | '}' => open -= 1, _ => {} }
        if c == by && open == 0 { out.push(&t[from..i]); from = i + c.len_utf8(); }
        last = c;
    }
    out.push(&t[from..]);
    out
}
fn split(t: &str, by: char) -> (&str, &str) { let v = pieces(t, by); (v[0], if v.len() > 1 { &t[v[0].len() + 1..] } else { "" }) }
fn find(t: &str, what: &str) -> Option<usize> {
    let (mut open, mut last) = (0, ' ');
    for (i, c) in t.char_indices() {
        if open == 0 && t[i..].starts_with(what) { return Some(i); }
        match c { '<' | '(' | '[' | '{' => open += 1, '>' if matches!(last, '-' | '=') => {} '>' | ')' | ']' | '}' => open -= 1, _ => {} }
        last = c;
    }
    None
}
/// The names and bounds in `<T: Store, U>`, `[K comparable, V any]` and
/// `where T: Store`.
pub(super) fn generics(t: &str) -> Vec<(String, Option<String>)> {
    let t = t.trim();
    let inner = if t.starts_with(['<', '[']) { bracket(t).0 } else { t.strip_prefix("where").unwrap_or(t) };
    let mut out = vec![];
    for p in pieces(inner, ',') {
        let p = p.trim().trim_start_matches("const ").trim_start_matches("in ").trim_start_matches("out ");
        let n = p.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(p.len());
        if n == 0 { continue; }
        let r = p[n..].trim().trim_start_matches("extends ").trim_start_matches(':');
        // Without a bound, what it is if nobody says: `T = Box`.
        let r = pieces(r, '=').into_iter().map(str::trim).find(|r| !r.is_empty()).unwrap_or("");
        out.push((p[..n].to_string(), (!matches!(r, "" | "any" | "comparable")).then(|| r.to_string())));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn types_come_to_one_spelling() {
        let any = |n: &str| match n { "T" => Some(None), "S" => Some(Some("Store".to_string())), _ => None };
        for (d, t, want) in [
            (Dialect::TypeScript, ": Store", "Store"), (Dialect::Rust, "&'a mut Arc<a::Store>", "Arc<a/Store>"), (Dialect::TypeScript, "Promise<Store | undefined>", "Promise<Store>"),
            (Dialect::TypeScript, "Store[]", "List<Store>"), (Dialect::Go, "[]*kv.Store", "List<kv/Store>"), (Dialect::Go, "(*Store, error)", "(Store,error)"), (Dialect::Go, "(s *kv.Store, err error)", "(kv/Store,error)"),
            (Dialect::TypeScript, "A | B | null", "A|B"), (Dialect::TypeScript, "Map<string, Store>", "Map<string,Store>"), (Dialect::Go, "map[string][]Store", "map<string,List<Store>>"),
            (Dialect::Python, "Optional[\"Store\"]", "Optional<Store>"), (Dialect::Python, "'Store'", "Store"), (Dialect::Python, "Callable[[int, Store], str]", "fn(int,Store)str"),
            (Dialect::TypeScript, "(x: A, y?: B) => Promise<C>", "fn(A,B)Promise<C>"), (Dialect::Go, "func(int, s Store) string", "fn(int,Store)string"), (Dialect::Rust, "impl Fn(&A) -> Vec<B> + Send", "fn(A)Vec<B>"),
            (Dialect::Rust, "[T; 4]", "List<$T>"), (Dialect::Rust, "Box<dyn Iterator<Item = &'a S>>", "Box<Iterator<$S<Store>>>"), (Dialect::TypeScript, "{ a: string } & Base", "{3}|Base"),
            (Dialect::TypeScript, "typeof a.b", "'a/b"), (Dialect::TypeScript, "Row[\"key\"][]", "List<At<Row,key>>"), (Dialect::TypeScript, "[A, B]", "(A,B)"), (Dialect::TypeScript, "\"a\" | \"b\"", ""), (Dialect::Rust, "()", ""),
            (Dialect::Rust, "&mut dyn FnMut(&[X], Y)", "fn(List<X>,Y)?"), (Dialect::Rust, "Self::Item", "Self/Item"),
        ] { assert_eq!(written(t, &Around { dialect: d, def: Some(3), any: &any, untold: &[] }).unwrap_or_default(), want, "{t}"); }
        assert_eq!(generics("<T: Store + Send, U = X, 'a>"), [("T".into(), Some("Store + Send".into())), ("U".into(), Some("X".into()))]);
        assert_eq!(generics("[K comparable, V Store]"), [("K".into(), None), ("V".into(), Some("Store".into()))]);
    }
}
