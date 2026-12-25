//! What can be asked, as one list. Help, search and the answer to a name that
//! does not exist are all made from the manifests, so a plugin or a project's
//! own check is found like anything built in.

use crate::Manifest;

/// The kinds of questions, in the order to read them.
pub const GROUPS: &[(&str, &str)] = &[
    ("change", "What did my change do?"),
    ("structure", "How is the code tied together?"),
    ("quality", "What is hard to follow, copied, unused, or against the rules?"),
    ("bugs", "Where are bugs likely, and who knows the code?"),
    ("search", "Which code is like this?"),
    ("project", "What is in this project, and how well is it understood?"),
];

/// The whole list, with headings.
pub fn list(all: &[Manifest]) -> String {
    let own = |m: &Manifest| if m.group.is_empty() { "own".to_string() } else { m.group.clone() };
    let mut groups: Vec<(String, String)> = GROUPS.iter().map(|g| (g.0.into(), g.1.into())).collect();
    for g in all.iter().map(own) { if !groups.iter().any(|x| x.0 == g) { groups.push((g.clone(), if g == "own" { "This project's own".into() } else { g })); } }
    let wide = all.iter().map(|m| m.id.len()).max().unwrap_or(0);
    let mut out = String::new();
    for (g, title) in groups {
        let here: Vec<_> = all.iter().filter(|m| own(m) == g).collect();
        if here.is_empty() { continue; }
        out += &format!("{title}\n{}\n", here.iter().map(|m| line(m, wide)).collect::<String>());
    }
    out
}
fn line(m: &Manifest, wide: usize) -> String { format!("  {:wide$}  {}\n", m.id, m.question) }

/// All about one.
pub fn page(m: &Manifest) -> String {
    let mut out = format!("{}: {}\n", m.id, m.question);
    if let Some(p) = m.subject() { out += &format!("\nIt is about {}, which needs no name.\n", if p.name == "path" { "a `path`".into() } else { format!("`{}`", p.name) }); }
    if !m.params.is_empty() {
        let wide = m.params.iter().map(|p| p.name.len()).max().unwrap_or(0);
        out += "\nParameters, each as name=value:\n";
        for p in &m.params { out += &format!("  {:wide$}  {}{}\n", p.name, p.help, match &p.default { serde_json::Value::Null => String::new(), serde_json::Value::String(s) if s.is_empty() => String::new(), d => format!(" [{}]", d.as_str().map_or(d.to_string(), str::to_string)) }); }
    }
    if !m.part_of.is_empty() { out += &format!("\nPart of: {}\n", m.part_of.join(", ")); }
    if !m.details.is_empty() { out += &format!("\n{}\n", m.details); }
    out
}

/// Entries that answer to these words, the best first.
pub fn find<'m>(all: &'m [Manifest], text: &str) -> Vec<&'m Manifest> {
    let want = words(text);
    let mut v: Vec<(f64, &Manifest)> = all.iter().map(|m| {
        let (id, other, question) = (words(&m.id), words(&m.words.join(" ")), words(&m.question));
        let score = want.iter().map(|w| {
            let in_ = |v: &[String]| v.contains(w);
            let near = || aperture_model::nearest(w, id.iter().map(String::as_str)).is_some();
            if in_(&id) { 4.0 } else if in_(&other) { 3.0 } else if near() { 2.5 } else if in_(&question) { 1.0 } else { 0.0 }
        }).sum();
        (score, m)
    }).filter(|x: &(f64, _)| x.0 > 0.0).collect();
    v.sort_by(|a, b| b.0.total_cmp(&a.0));
    let best = v.first().map_or(0.0, |x| x.0);
    v.into_iter().take_while(|x| x.0 * 2.0 >= best).take(5).map(|x| x.1).collect()
}
/// Answers to a name that no analysis has.
pub fn unknown(all: &[Manifest], name: &str) -> String {
    let near = find(all, name);
    if near.is_empty() { return format!("analysis `{name}`; `aperture analyze` lists them all"); }
    let wide = near.iter().map(|m| m.id.len()).max().unwrap_or(0);
    format!("analysis `{name}`. Near it:\n{}", near.iter().map(|m| line(m, wide)).collect::<String>().trim_end())
}

/// Words without endings, and without those that say nothing.
fn words(t: &str) -> Vec<String> {
    const EMPTY: &[&str] = &["the", "and", "are", "for", "that", "this", "with", "what", "which", "where", "who", "how", "does", "should", "can", "code", "file", "from", "most", "have", "has", "did", "its", "project", "their", "use"];
    t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 2 && !EMPTY.contains(w)).map(|w| {
        let w = ["ing", "ed", "es", "s", "e"].iter().find_map(|e| w.strip_suffix(e).filter(|r| r.len() > 2)).unwrap_or(w);
        // `cutting`, `cut`
        let b = w.as_bytes();
        if b.len() > 3 && b[b.len() - 1] == b[b.len() - 2] && w.is_ascii() { w[..w.len() - 1].to_string() } else { w.to_string() }
    }).collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn found_by_other_words_and_by_a_slip() {
        let all = [Manifest::new("cycles", "Which files import each other in a circle?").words("circular,feedback arc set"), Manifest::new("clones", "Which functions were copied?").words("duplicate"), Manifest::new("risk", "Which files are likely to have bugs?")];
        let first = |t: &str| find(&all, t).first().map(|m| m.id.as_str());
        assert_eq!((first("circular imports"), first("duplicated code"), first("cycels"), first("where are the bugs"), first("weather")), (Some("cycles"), Some("clones"), Some("cycles"), Some("risk"), None));
    }
}
