//! What a function takes, and what callers have to do when that changes.

use aperture_module_api::tree_sitter::Node as Syntax;
use aperture_module_api::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parameter {
    /// Empty where only its type is written.
    pub name: String,
    /// What is written of its type, or of what else it is.
    pub is: String,
    /// Callers may leave it out.
    pub optional: bool,
    /// It is given by name, wherever it stands.
    pub by_name: bool,
}
/// The parameters of the function whose name starts at `at`; `None` if it is
/// no function, or not there.
pub fn of(files: &dyn FactsView, path: &str, src: &str, at: u32) -> Option<Vec<Parameter>> {
    let (tree, v) = (files.parse(path, src)?, files.vocabulary(path)?);
    let text = |n: Syntax| src.get(n.byte_range()).unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
    let list = list(tree.root_node().descendant_for_byte_range(at as usize, at as usize + 1)?)?;
    let mut c = list.walk();
    let mut out = vec![];
    let mut after = false;
    for p in list.named_children(&mut c) {
        let has = |kinds: &[&str]| kinds.contains(&p.kind()) || p.named_child(0).is_some_and(|i| kinds.contains(&i.kind()));
        let by_name = after || has(v.by_name.1);
        after |= has(v.by_name.0);
        if !v.parameters.contains(&p.kind()) { continue; }
        let is = p.child_by_field_name("type").map(text).unwrap_or_default();
        let inner = p.named_child(0);
        let optional = has(v.optional) || p.child_by_field_name("value").is_some();
        let mut c = p.walk();
        // `a, b int` is two of them.
        let mut names: Vec<String> = p.children_by_field_name("name", &mut c).map(text).collect();
        if names.is_empty() {
            let own = p.child_by_field_name("pattern").or(inner.filter(|i| Some(i.id()) != p.child_by_field_name("type").map(|t| t.id())));
            // One that is taken apart where it comes in has no name.
            let plain = |t: String| { let t = t.strip_prefix("mut ").unwrap_or(&t); if t.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '*' | '.' | '&' | '\'' | ' ')) { t.to_string() } else { String::new() } };
            names.push(match own { Some(n) => plain(text(n)), None if is.is_empty() => plain(text(p)), None => String::new() });
        }
        out.extend(names.into_iter().map(|name| Parameter { name, is: is.clone(), optional, by_name }));
    }
    Some(out)
}
fn list(name: Syntax<'_>) -> Option<Syntax<'_>> {
    let mut n = Some(name);
    for _ in 0..4 {
        let x = n?;
        if let Some(p) = x.child_by_field_name("parameters").or_else(|| x.child_by_field_name("value")?.child_by_field_name("parameters")) { return Some(p); }
        n = x.parent();
    }
    None
}

/// What became of the parameters, as a caller sees it.
#[derive(Clone, Debug, PartialEq)]
pub enum Difference {
    Removed(String),
    /// A new one that has to be given, or an old one that now has to be.
    Required(String),
    /// The same ones in another order.
    Reordered,
    /// The type of this one is written differently.
    Retyped(String),
    /// From, to: matters only to those who name it.
    Renamed(String, String),
    /// A new one that can be left out.
    Optional(String),
    /// It can now be left out.
    Relaxed(String),
}
impl Difference {
    /// Does every call have to change that was right before?
    pub fn breaks(&self) -> bool { matches!(self, Difference::Removed(_) | Difference::Required(_) | Difference::Reordered) }
    /// Is every call right that was right before?
    pub fn harmless(&self) -> bool { matches!(self, Difference::Optional(_) | Difference::Relaxed(_)) }
    pub fn says(&self) -> String {
        match self {
            Difference::Removed(n) => format!("parameter `{n}` is gone"),
            Difference::Required(n) => format!("parameter `{n}` has to be given"),
            Difference::Reordered => "the parameters stand in another order".into(),
            Difference::Retyped(n) => format!("parameter `{n}` has another type"),
            Difference::Renamed(a, b) => format!("parameter `{a}` is now called `{b}`"),
            Difference::Optional(n) => format!("parameter `{n}` is new and can be left out"),
            Difference::Relaxed(n) => format!("parameter `{n}` can now be left out"),
        }
    }
}
pub fn compare(old: &[Parameter], new: &[Parameter]) -> Vec<Difference> {
    let named = |p: &Parameter| !p.name.is_empty() && p.name != "_";
    // By name, or by place for one that has no partner of its name.
    let mut to: Vec<Option<usize>> = old.iter().map(|o| new.iter().position(|n| named(o) && n.name == o.name)).collect();
    for i in 0..old.len() {
        if to[i].is_none() && i < new.len() && !to.contains(&Some(i)) && (new[i].is == old[i].is || old.len() == new.len()) { to[i] = Some(i); }
    }
    let said = |p: &Parameter, i: usize| if p.name.is_empty() { format!("{}", i + 1) } else { p.name.clone() };
    let mut out = vec![];
    for (i, (o, t)) in old.iter().zip(&to).enumerate() {
        let Some(n) = t.map(|t| &new[t]) else { out.push(Difference::Removed(said(o, i))); continue };
        if n.name != o.name && named(o) && named(n) { out.push(Difference::Renamed(o.name.clone(), n.name.clone())); }
        if n.is != o.is { out.push(Difference::Retyped(said(n, i))); }
        match (o.optional, n.optional) { (true, false) => out.push(Difference::Required(said(n, i))), (false, true) => out.push(Difference::Relaxed(said(n, i))), _ => {} }
    }
    let kept: Vec<usize> = to.iter().flatten().copied().collect();
    let placed: Vec<usize> = kept.iter().copied().filter(|k| !new[*k].by_name).collect();
    if !placed.is_sorted() { out.push(Difference::Reordered); }
    for (i, n) in new.iter().enumerate().filter(|(i, _)| !kept.contains(i)) {
        out.push(if !n.optional { Difference::Required(said(n, i)) }
            // One in the middle moves those after it.
            else if !n.by_name && placed.iter().any(|k| *k > i) { Difference::Reordered } else { Difference::Optional(said(n, i)) });
    }
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(s: &str) -> Vec<Parameter> { s.split(',').filter(|x| !x.is_empty()).map(|x| { let (n, t) = x.split_once(':').unwrap_or((x, "")); Parameter { name: n.trim_end_matches('?').into(), is: t.into(), optional: n.ends_with('?'), by_name: t == "named" } }).collect() }
    #[test]
    fn what_callers_have_to_do() {
        use Difference::*;
        let d = |a: &str, b: &str| compare(&p(a), &p(b));
        assert_eq!(d("a:int,b", "a:int,b"), []);
        assert_eq!(d("a", "a,b?"), [Optional("b".into())]);
        assert_eq!(d("a", "a,b"), [Required("b".into())]);
        assert_eq!(d("a,b?", "a,b"), [Required("b".into())]);
        assert_eq!(d("a,b", "a,b?"), [Relaxed("b".into())]);
        assert_eq!(d("a,b", "a"), [Removed("b".into())]);
        assert_eq!(d("a:x,b:y", "b:y"), [Removed("a".into())]);
        assert_eq!(d("a,b", "b,a"), [Reordered]);
        assert_eq!(d("a,b", "a,c?,b"), [Reordered]);
        assert_eq!(d("a,b?:named", "a,c?:named,b?:named"), [Optional("c".into())]);
        assert_eq!(d("a:int", "b:int"), [Renamed("a".into(), "b".into())]);
        assert_eq!(d("a:int", "a:str"), [Retyped("a".into())]);
        assert_eq!(d(":int,:int", ":int,:str"), [Retyped("2".into())]);
        assert_eq!(d("", "a"), [Required("a".into())]);
    }
}
