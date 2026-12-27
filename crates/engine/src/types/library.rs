//! What is known of a language's own types: the rules of its `library`.

use super::Ty;
use rustc_hash::{FxHashMap, FxHashSet};

#[derive(Clone, Debug, Default)]
pub(crate) struct Rule { pub takes: Vec<Ty>, pub gives: Option<Ty> }
#[derive(Default)]
pub(crate) struct Library { rules: FxHashMap<String, FxHashMap<String, Rule>>, stands: FxHashMap<String, usize>, functions: FxHashMap<String, Rule>, globals: FxHashMap<String, String>, common: FxHashSet<String>, runs: FxHashMap<String, String> }

impl Library {
    pub fn new(text: &str) -> Self {
        let mut l = Library::default();
        let mut groups: FxHashMap<&str, &str> = FxHashMap::default();
        for line in text.lines().map(|t| t.split('#').next().unwrap_or("").trim()).filter(|t| !t.is_empty()) {
            if let Some((name, all)) = line.split_once(" : ") { groups.insert(name.trim(), all.trim()); continue; }
            if let Some((what, method)) = line.split_once(" -> ") { l.runs.insert(what.trim().into(), method.trim().into()); continue; }
            if let Some(names) = line.strip_prefix("global ") { if let Some((names, of)) = names.split_once(" = ") { l.globals.extend(names.split(',').map(|n| (n.trim().to_string(), of.trim().to_string()))); } continue; }
            let (left, gives) = line.split_once(" = ").map_or((line, None), |(a, b)| (a, Some(b.trim())));
            let mut words = left.split_whitespace();
            let Some(names) = words.next() else { continue };
            let names: Vec<&str> = names.split(',').flat_map(|n| groups.get(n).copied().unwrap_or(n).split(',')).collect();
            let (mut members, mut takes) = (vec![], vec![]);
            for w in words {
                if let Some(m) = w.strip_prefix('.') { members.push(m); } else if w.starts_with('(') && let Ty::Row(v) = Ty::rule(w) { takes = v; }
            }
            let rule = Rule { takes, gives: gives.map(Ty::rule) };
            if names == ["-"] { l.common.extend(members.iter().map(|m| m.to_string())); continue; }
            for n in names {
                if let Some(f) = n.strip_suffix("()") { l.functions.insert(f.into(), rule.clone()); }
                else if members.is_empty() { if let Some(Ty::Arg(i)) = rule.gives { l.stands.insert(n.into(), i); } }
                else { for m in &members { l.rules.entry(n.into()).or_default().insert((*m).into(), rule.clone()); } }
            }
        }
        l
    }
    pub fn member(&self, of: &str, name: &str) -> Option<&Rule> { self.rules.get(of)?.get(name) }
    /// For a type that stands for what is in it: which part that is.
    pub fn inner(&self, of: &str) -> Option<usize> { self.stands.get(of).copied() }
    /// The method that is run by what is written without its name, `[*]`.
    pub fn runs(&self, what: &str) -> Option<&str> { self.runs.get(what).map(|m| m.as_str()) }
    /// Whether so many things have a method of this name that it tells nothing.
    pub fn is_common(&self, name: &str) -> bool { self.common.contains(name) }
    /// The type of a variable that is there without an import.
    pub fn global(&self, name: &str) -> Option<&str> { self.globals.get(name).map(|t| t.as_str()) }
    pub fn function(&self, name: &str) -> Option<&Rule> { self.functions.get(name) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_rule_says_what_is_taken_and_given_back() {
        let l = Library::new("Lists : Vec,List\nLists .map (fn(0)) = List<$> # a comment\nArc = 0\nref() = Ref<0>\n");
        let r = l.member("Vec", "map").unwrap();
        assert_eq!(r.takes, [Ty::Fn(vec![Ty::Arg(0)], Box::new(Ty::Unknown))]);
        assert_eq!(r.gives, Some(Ty::Lib("List".into(), vec![Ty::Back])));
        assert_eq!((l.inner("Arc"), l.inner("Vec")), (Some(0), None));
        assert!(l.function("ref").is_some() && l.member("Arc", "map").is_none());
    }
}
