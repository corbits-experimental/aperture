//! What the text of a signature says about parameters and results.

/// What follows the name that a signature declares. A receiver before it can
/// have the same: `func (w word) word()`.
fn after<'a>(signature: &'a str, name: &str) -> Option<&'a str> {
    let part = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let whole = || signature.match_indices(name).map(|(i, _)| (&signature[..i], &signature[i + name.len()..])).filter(|(a, b)| !a.ends_with(part) && !b.starts_with(part)).map(|x| x.1);
    whole().find(|r| r.trim_start().starts_with(['(', '[', '<'])).or_else(|| whole().next()).or_else(|| Some(&signature[signature.find(name)? + name.len()..]))
}
/// What stands in the parentheses at the start of `list`, and the results
/// after them.
fn takes_and_gives(list: &str) -> Option<(&str, &str)> {
    let mut open = 0;
    let end = list.char_indices().find(|(_, c)| { match c { '(' => open += 1, ')' => open -= 1, _ => {} } open == 0 })?.0;
    let gives = list[end + 1..].trim().trim_end_matches('{').trim();
    Some((&list[1..end], gives.strip_prefix('(').and_then(|r| r.strip_suffix(')')).unwrap_or(gives)))
}
/// Go has two names for some types.
fn basic(name: &str) -> &str { match name { "byte" => "uint8", "rune" => "int32", n => n } }

/// What a function of Go takes and gives back, each as the last name of its
/// type, for in Go a method only fits if all are the same. None if it cannot
/// be read from the signature.
pub(crate) fn types_of(signature: &str, name: &str) -> Option<(Vec<String>, Vec<String>)> {
    if signature.contains(['…', '`', '/']) { return None; }
    let list = after(signature, name)?.trim_start();
    if !list.starts_with('(') { return None; }
    let (takes, gives) = takes_and_gives(list)?;
    Some((types_in(takes)?, types_in(gives)?))
}
fn types_in(list: &str) -> Option<Vec<String>> {
    let (mut parts, mut open, mut from) = (vec![], 0i32, 0);
    for (i, c) in list.char_indices() { match c { '(' | '[' | '{' => open += 1, ')' | ']' | '}' => open -= 1, ',' if open == 0 => { parts.push(list[from..i].trim()); from = i + 1; } _ => {} } }
    parts.push(list[from..].trim());
    parts.retain(|p| !p.is_empty());
    // `a, b string`: a name stands before its type, or before the next.
    fn named(p: &str) -> Option<&str> { p.split_once(char::is_whitespace).filter(|(n, _)| *n != "chan" && n.chars().all(|c| c.is_alphanumeric() || c == '_')).map(|x| x.1.trim()) }
    let mut out: Vec<String> = vec![];
    let any = parts.iter().any(|p| named(p).is_some());
    let mut next = "";
    for p in parts.iter().rev() {
        if any { if let Some(t) = named(p) { next = t; } } else { next = p; }
        // The names in the type of a function count for nothing, but differ.
        if next.contains("func(") || next.contains("struct{") || next.contains("interface{") && next != "interface{}" { return None; }
        out.push(without_packages(next).replace("interface{}", "any"));
    }
    out.reverse();
    Some(out)
}
/// `map[kv.Key]*kv.Store` as `map[Key]*Store`.
fn without_packages(t: &str) -> String {
    let (mut out, mut word) = (String::new(), String::new());
    for c in t.chars().chain([' ']) {
        if c.is_alphanumeric() || c == '_' { word.push(c); continue; }
        if c != '.' || word.is_empty() { out += basic(&word); if !c.is_whitespace() { out.push(c); } }
        word.clear();
    }
    out
}
/// Whether two functions of Go may give back the same: not if it is a
/// different number of things, or `string` in one and `int` in the other.
pub(crate) fn gives_same(a: &str, m: &str, b: &str, n: &str) -> bool {
    const BASIC: &[&str] = &["bool", "error", "string", "int", "int8", "int16", "int32", "int64", "uint", "uint8", "uint16", "uint32", "uint64", "uintptr", "float32", "float64", "complex64", "complex128"];
    let all = |s, name| -> Option<Vec<&str>> {
        let list = after(s, name)?;
        let r = takes_and_gives(&list[list.find('(')?..])?.1;
        if r.contains(['…', '`', '/', '(', '[', '{']) { return None; }
        Some(r.split(',').map(str::trim).filter(|p| !p.is_empty()).map(|p| basic(p.rsplit(' ').next().unwrap_or(p))).collect())
    };
    let (Some(x), Some(y)) = (all(a, m), all(b, n)) else { return true };
    x.len() == y.len() && x.iter().zip(&y).all(|(x, y)| x == y || !BASIC.contains(x) || !BASIC.contains(y))
}
/// How many parameters a signature lists after the name, if it has a list.
pub(crate) fn arity(signature: &str, name: &str) -> Option<usize> {
    let rest = after(signature, name)?;
    let list = &rest[rest.find('(')?..];
    let (mut deep, mut commas, mut any, mut before) = (0i32, 0, false, ' ');
    for c in list.chars() {
        match c {
            '(' | '[' | '{' | '<' => deep += 1,
            '>' if matches!(before, '=' | '-') => {}
            ')' | ']' | '}' | '>' => { deep -= 1; if deep == 0 { return Some(if any { commas + 1 - (before == ',') as usize } else { 0 }); } }
            ',' if deep == 1 => commas += 1,
            c if deep >= 1 && !c.is_whitespace() => any = true,
            _ => {}
        }
        if !c.is_whitespace() { before = c; }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::arity;
    #[test]
    fn parameters() {
        for (s, n, want) in [("func (o One) Run(x int, f func(a, b int) error) error", "Run", Some(2)), ("send(x: number): void", "send", Some(1)), ("close()", "close", Some(0)), ("run: (a: Map<string, X>, b: (c, d) => void) => void", "run", Some(2)), ("f(a,\n b,\n)", "f", Some(2)), ("title = 1", "title", None)] { assert_eq!(arity(s, n), want, "{s}"); }
    }
}
