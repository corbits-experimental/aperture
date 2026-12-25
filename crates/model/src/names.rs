//! Identifier splitting, shared by text indexing and querying.

/// Terms one after another in one string.
#[derive(Clone, Debug, Default)]
pub struct Terms { text: String, ends: Vec<u32> }
impl Terms {
    /// Lowercase terms of a text: every identifier whole, plus its parts.
    /// `parseHTTPConfig2` gives `parsehttpconfig2, parse, http, config2`.
    pub fn of(text: &str) -> Terms {
        let mut out = Terms { text: String::with_capacity(text.len() * 2), ends: Vec::with_capacity(text.len() / 4) };
        for word in text.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$')).filter(|w| !w.is_empty()) {
            let whole = word.trim_matches(['_', '$']);
            let mut parts = 0;
            split(word, &mut |_| parts += 1);
            if parts != 1 && !whole.is_empty() { out.push(whole); }
            split(word, &mut |p| out.push(p));
        }
        out
    }
    fn push(&mut self, word: &str) {
        if word.is_ascii() {
            let at = self.text.len();
            self.text.push_str(word);
            self.text[at..].make_ascii_lowercase();
        } else { self.text.push_str(&word.to_lowercase()); }
        self.ends.push(self.text.len() as u32);
    }
    pub fn len(&self) -> usize { self.ends.len() }
    pub fn is_empty(&self) -> bool { self.ends.is_empty() }
    pub fn get(&self, i: usize) -> Option<&str> { Some(&self.text[if i == 0 { 0 } else { self.ends[i - 1] as usize }..*self.ends.get(i)? as usize]) }
    pub fn iter(&self) -> impl Iterator<Item = &str> { (0..self.len()).filter_map(|i| self.get(i)) }
}
/// See [`Terms::of`].
pub fn terms(text: &str) -> Vec<String> { Terms::of(text).iter().map(String::from).collect() }

/// Split camelCase, PascalCase, snake_case and acronyms. Digits stay attached to
/// the letters before them, so `sha256` and `utf8` survive.
fn split(word: &str, part: &mut dyn FnMut(&str)) {
    for chunk in word.split(['_', '$']).filter(|c| !c.is_empty()) {
        let (mut start, mut before) = (0, None::<char>);
        let mut cs = chunk.char_indices().peekable();
        while let Some((i, c)) = cs.next() {
            let next_lower = cs.peek().is_some_and(|(_, n)| n.is_lowercase());
            if c.is_uppercase() && before.is_some_and(|p| p.is_lowercase() || p.is_numeric() || (p.is_uppercase() && next_lower)) {
                part(&chunk[start..i]);
                start = i;
            }
            before = Some(c);
        }
        part(&chunk[start..]);
    }
}
pub fn split_identifier(word: &str) -> Vec<String> {
    let mut out = vec![];
    split(word, &mut |p| out.push(p.to_lowercase()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn splits() {
        assert_eq!(split_identifier("parseHTTPConfig"), ["parse", "http", "config"]);
        assert_eq!(split_identifier("sha256_digest"), ["sha256", "digest"]);
        assert_eq!(split_identifier("__init__"), ["init"]);
        assert_eq!(terms("fooBar(x)"), ["foobar", "foo", "bar", "x"]);
        assert_eq!(terms("größeÄndern"), ["größeändern", "größe", "ändern"]);
        assert_eq!(terms("a parseHTTPConfig2, _x"), ["a", "parsehttpconfig2", "parse", "http", "config2", "x"]);
        assert!(terms("___").is_empty());
    }
}
/// The likeliest thing meant by a misspelt word.
pub fn nearest<'a>(w: &str, all: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let far = |a: &str, b: &str| -> usize {
        let (a, b): (Vec<char>, Vec<char>) = (a.to_lowercase().chars().collect(), b.to_lowercase().chars().collect());
        let mut d: Vec<usize> = (0..=b.len()).collect();
        for i in 1..=a.len() { let mut last = d[0]; d[0] = i; for j in 1..=b.len() { let x = (d[j] + 1).min(d[j - 1] + 1).min(last + (a[i - 1] != b[j - 1]) as usize); last = d[j]; d[j] = x; } }
        d[b.len()]
    };
    all.into_iter().map(|x| (far(w, x), x)).filter(|(d, x)| *d <= 1 + x.chars().count().min(w.chars().count()) / 4).min().map(|x| x.1)
}
