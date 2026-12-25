//! Turns reports into text for programs, terminals, documents and browsers.

mod sarif;
mod svg;
pub use sarif::Sarif;
pub use svg::Svg;

use aperture_model::*;
use aperture_module_api::*;
use serde_json::Value;
use std::fmt::Write;
use std::sync::Arc;

pub fn all() -> Vec<Arc<dyn Renderer>> {
    vec![Arc::new(Json), Arc::new(Text), Arc::new(Compact), Arc::new(Markdown), Arc::new(Csv), Arc::new(Mermaid), Arc::new(Dot), Arc::new(Svg), Arc::new(Sarif)]
}

/// Compact numbers without trailing zeros.
pub(crate) fn num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 { format!("{v:.0}") } else { let s = format!("{v:.3}"); s.trim_end_matches('0').trim_end_matches('.').to_string() }
}
fn cell(v: &Value) -> String {
    match v { Value::String(s) => s.clone(), Value::Number(n) => n.as_f64().map_or_else(|| n.to_string(), num), Value::Null => String::new(), v => v.to_string() }
}
/// The message, and the way there if there is one.
fn told(f: &Finding) -> String {
    if f.trail.is_empty() { return f.message.clone(); }
    format!("{}: {}", f.message, f.trail.iter().map(|s| format!("{} ({})", s.says, place(&s.at))).collect::<Vec<_>>().join(" → "))
}
fn place(l: &Location) -> String { if l.line == 0 { l.path.clone() } else { format!("{}:{}", l.path, l.line) } }

/// Any shape as rows, for formats that only know tables.
fn table(s: &Shape) -> (Vec<String>, Vec<Vec<String>>) {
    let head = |h: &[&str]| h.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    match s {
        Shape::Table { columns, rows } => (columns.clone(), rows.iter().map(|r| r.iter().map(cell).collect()).collect()),
        Shape::Ranking { metric, items } => {
            // Nested details stay in JSON.
            let mut keys: Vec<&String> = vec![];
            for i in items { for (k, v) in &i.extra { if !v.is_array() && !v.is_object() && !keys.contains(&k) { keys.push(k); } } }
            let mut h = vec![metric.clone(), "name".into()];
            h.extend(keys.iter().map(|k| k.replace('_', " ")));
            h.push("at".into());
            (h, items.iter().map(|i| { let mut r = vec![num(i.value), i.label.clone()]; r.extend(keys.iter().map(|k| i.extra.get(*k).map(cell).unwrap_or_default())); r.push(place(&i.at)); r }).collect())
        }
        Shape::Histogram { metric, buckets } => (vec![metric.clone(), "count".into()], buckets.iter().map(|b| vec![range(b), b.count.to_string()]).collect()),
        Shape::Matrix { rows, columns, values } => {
            let mut out = vec![];
            for (r, v) in rows.iter().zip(values) { for (c, x) in columns.iter().zip(v) { if *x != 0.0 { out.push(vec![r.clone(), c.clone(), num(*x)]); } } }
            (head(&["row", "column", "value"]), out)
        }
        Shape::Tree { root } => {
            fn go(t: &TreeNode, d: usize, out: &mut Vec<Vec<String>>) {
                out.push(vec![format!("{}{}", "  ".repeat(d), t.label), num(t.size), num(t.color), t.at.as_ref().map(place).unwrap_or_default()]);
                for c in &t.children { go(c, d + 1, out); }
            }
            let mut out = vec![];
            go(root, 0, &mut out);
            (head(&["name", "size", "color", "at"]), out)
        }
        Shape::Graph { links, .. } => (head(&["from", "to", "weight", "via"]), links.iter().map(|l| vec![l.from.clone(), l.to.clone(), num(l.weight), l.label.clone()]).collect()),
        Shape::Series { lines, .. } => (head(&["series", "time", "value"]), lines.iter().flat_map(|l| l.points.iter().map(|p| vec![l.name.clone(), p.0.to_string(), num(p.1)])).collect()),
        Shape::Sections { sections } => (head(&["section", "rows"]), sections.iter().map(|r| vec![r.title.clone(), table(&r.shape).1.len().to_string()]).collect()),
        Shape::Findings { items } => (head(&["severity", "rule", "at", "message"]), items.iter().map(|f| vec![format!("{:?}", f.severity).to_lowercase(), f.rule.clone(), place(&f.at), told(f)]).collect()),
    }
}
pub(crate) fn range(b: &Bucket) -> String {
    if b.to - b.from <= 1.0 { num(b.from) } else { format!("{}–{}", num(b.from), num(b.to - 1.0)) }
}
fn footer(r: &Report) -> Vec<String> {
    let mut v = r.notes.clone();
    if r.omitted > 0 { v.push(format!("{} more not shown.", r.omitted)); }
    v.extend(r.next.iter().map(|n| n.to_string()));
    v
}

/// Parts one after another, then what holds for all of them. `head` writes a
/// title; formats without titles have none.
fn sections(f: &dyn Renderer, r: &Report, head: Option<fn(&str) -> String>) -> Option<Result<String>> {
    let Shape::Sections { sections } = &r.shape else { return None };
    let parts: Result<Vec<String>> = sections.iter().map(|s| f.render(s)).collect();
    Some(parts.map(|mut p| {
        if let Some(h) = head { p.insert(0, h(&r.title)); p.extend(footer(r).into_iter().map(|n| n + "\n")); }
        p.join("\n")
    }))
}

pub struct Json;
impl Renderer for Json {
    fn id(&self) -> &'static str { "json" }
    fn supports(&self, _: &Shape) -> bool { true }
    fn render(&self, r: &Report) -> Result<String> { serde_json::to_string_pretty(r).map_err(|e| Error::backend("json", e)) }
}

pub struct Text;
impl Renderer for Text {
    fn id(&self) -> &'static str { "text" }
    fn supports(&self, _: &Shape) -> bool { true }
    fn render(&self, r: &Report) -> Result<String> {
        if let Some(x) = sections(self, r, Some(|t| format!("{t}\n{}\n", "═".repeat(t.chars().count())))) { return x; }
        let mut o = format!("{}\n{}\n\n", r.title, "─".repeat(r.title.chars().count()));
        match &r.shape {
            Shape::Tree { root } => {
                // Children of a file need not repeat its name.
                fn go(t: &TreeNode, pre: &str, o: &mut String) {
                    let here = t.at.as_ref().map(|a| a.path.as_str());
                    for (i, c) in t.children.iter().enumerate() {
                        let last = i + 1 == t.children.len();
                        let at = c.at.as_ref().filter(|a| a.line > 0).map(|a| if here == Some(&a.path) { format!("  :{}", a.line) } else { format!("  {}", place(a)) }).unwrap_or_default();
                        let _ = writeln!(o, "{pre}{}{}{at}", if last { "└─ " } else { "├─ " }, c.label);
                        go(c, &format!("{pre}{}", if last { "   " } else { "│  " }), o);
                    }
                }
                let _ = writeln!(o, "{}", root.label);
                go(root, "", &mut o);
            }
            Shape::Histogram { buckets, .. } => {
                let max = buckets.iter().map(|b| b.count).max().unwrap_or(0).max(1);
                let w = buckets.iter().map(|b| range(b).chars().count()).max().unwrap_or(0);
                for b in buckets { let _ = writeln!(o, "{:>w$}  {:<40}  {}", range(b), "█".repeat(((b.count * 40).div_ceil(max)) as usize), b.count); }
            }
            s => {
                let (h, rows) = table(s);
                if rows.is_empty() { o.push_str("(none)\n"); for n in footer(r) { let _ = write!(o, "\n{n}\n"); } return Ok(o); }
                let w: Vec<usize> = (0..h.len()).map(|i| rows.iter().map(|r| r[i].chars().count()).chain([h[i].chars().count()]).max().unwrap_or(0).min(80)).collect();
                for r in std::iter::once(&h).chain(&rows) {
                    let l: Vec<String> = r.iter().zip(&w).map(|(c, w)| format!("{c:<w$}")).collect();
                    let _ = writeln!(o, "{}", l.join("  ").trim_end());
                }
            }
        }
        for n in footer(r) { let _ = write!(o, "\n{n}\n"); }
        Ok(o)
    }
}

/// For readers who pay for every character: no title, no alignment.
pub struct Compact;
impl Renderer for Compact {
    fn id(&self) -> &'static str { "compact" }
    fn supports(&self, _: &Shape) -> bool { true }
    fn render(&self, r: &Report) -> Result<String> {
        if let Some(x) = sections(self, r, Some(|t| format!("{t}\n"))) { return x; }
        let (h, rows) = table(&r.shape);
        let line = |c: &[String]| c.iter().map(|c| if c.trim().is_empty() { "-".into() } else { c.split_whitespace().collect::<Vec<_>>().join(" ") }).collect::<Vec<_>>().join("  ") + "\n";
        let mut o = String::new();
        if !rows.is_empty() { o.push_str(&line(&h)); rows.iter().for_each(|r| o.push_str(&line(r))); }
        for n in footer(r) { o.push_str(n.trim_end()); o.push('\n'); }
        if o.is_empty() { o.push_str("nothing\n"); }
        Ok(o)
    }
}

pub struct Markdown;
impl Renderer for Markdown {
    fn id(&self) -> &'static str { "markdown" }
    fn supports(&self, _: &Shape) -> bool { true }
    fn render(&self, r: &Report) -> Result<String> {
        if let Some(x) = sections(self, r, Some(|t| format!("# {t}\n"))) { return x; }
        let (h, rows) = table(&r.shape);
        let line = |c: &[String]| format!("| {} |\n", c.iter().map(|c| c.replace('|', "\\|").replace('\n', " ")).collect::<Vec<_>>().join(" | "));
        let mut o = format!("## {}\n\n{}|{}\n", r.title, line(&h), " --- |".repeat(h.len()));
        rows.iter().for_each(|r| o.push_str(&line(r)));
        for n in footer(r) { let _ = write!(o, "\n{n}\n"); }
        Ok(o)
    }
}

pub struct Csv;
impl Renderer for Csv {
    fn id(&self) -> &'static str { "csv" }
    fn supports(&self, s: &Shape) -> bool { !matches!(s, Shape::Table { columns, .. } if columns.is_empty()) }
    fn render(&self, r: &Report) -> Result<String> {
        if let Some(x) = sections(self, r, None) { return x; }
        let (h, rows) = table(&r.shape);
        let q = |c: &String| {
            // A leading formula character would run in a spreadsheet.
            let c = if c.starts_with(['=', '+', '-', '@']) && c.parse::<f64>().is_err() { format!("'{c}") } else { c.clone() };
            if c.contains([',', '"', '\n', '\r']) { format!("\"{}\"", c.replace('"', "\"\"")) } else { c }
        };
        Ok(std::iter::once(&h).chain(&rows).map(|r| r.iter().map(q).collect::<Vec<_>>().join(",") + "\n").collect())
    }
}

/// Nodes and links, from a graph or a tree.
fn links(s: &Shape) -> Option<(Vec<(String, String)>, Vec<(usize, usize, String, f64)>)> {
    match s {
        Shape::Graph { vertices, links } => {
            let ix: std::collections::HashMap<&str, usize> = vertices.iter().enumerate().map(|(i, v)| (v.id.as_str(), i)).collect();
            Some((vertices.iter().map(|v| (v.id.clone(), v.label.clone())).collect(), links.iter().filter_map(|l| Some((*ix.get(l.from.as_str())?, *ix.get(l.to.as_str())?, l.label.clone(), l.weight))).collect()))
        }
        Shape::Tree { root } => {
            fn go(t: &TreeNode, v: &mut Vec<(String, String)>, l: &mut Vec<(usize, usize, String, f64)>) -> usize {
                let i = v.len();
                v.push((i.to_string(), t.label.clone()));
                for c in &t.children { let j = go(c, v, l); l.push((i, j, String::new(), 1.0)); }
                i
            }
            let (mut v, mut l) = (vec![], vec![]);
            go(root, &mut v, &mut l);
            Some((v, l))
        }
        _ => None,
    }
}
pub struct Mermaid;
impl Renderer for Mermaid {
    fn id(&self) -> &'static str { "mermaid" }
    fn supports(&self, s: &Shape) -> bool { matches!(s, Shape::Graph { .. } | Shape::Tree { .. }) }
    fn render(&self, r: &Report) -> Result<String> {
        let (v, l) = links(&r.shape).ok_or_else(|| Error::invalid("mermaid needs a graph or tree"))?;
        let esc = |s: &str| s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;").replace('\n', " ");
        let mut o = String::from("flowchart TD\n");
        for (i, (_, label)) in v.iter().enumerate() { let _ = writeln!(o, "  n{i}[\"{}\"]", esc(label)); }
        for (a, b, t, _) in l { let _ = if t.is_empty() { writeln!(o, "  n{a} --> n{b}") } else { writeln!(o, "  n{a} -->|\"{}\"| n{b}", esc(&t)) }; }
        Ok(o)
    }
}
pub struct Dot;
impl Renderer for Dot {
    fn id(&self) -> &'static str { "dot" }
    fn supports(&self, s: &Shape) -> bool { matches!(s, Shape::Graph { .. } | Shape::Tree { .. }) }
    fn render(&self, r: &Report) -> Result<String> {
        let (v, l) = links(&r.shape).ok_or_else(|| Error::invalid("dot needs a graph or tree"))?;
        let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', " ");
        let mut o = String::from("digraph {\n  node [shape=box];\n");
        for (i, (_, label)) in v.iter().enumerate() { let _ = writeln!(o, "  n{i} [label=\"{}\"];", esc(label)); }
        for (a, b, t, w) in l { let _ = writeln!(o, "  n{a} -> n{b} [label=\"{}\", weight={}];", esc(&t), w.max(1.0) as u64); }
        o.push_str("}\n");
        Ok(o)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn samples() -> Vec<Report> {
        let evil = "a\"<b>|&\n,=x";
        let leaf = |l: &str, s| TreeNode { label: l.into(), size: s, color: s, at: Some(Location { id: None, path: evil.into(), line: 3 }), children: vec![] };
        vec![
            Report::new(evil, Shape::Table { columns: vec![evil.into()], rows: vec![vec![evil.into()]] }),
            Report::ranking(evil, evil, vec![RankItem { label: evil.into(), value: 2.5, at: Default::default(), extra: Default::default() }], 5),
            Report::ranking("empty", "x", vec![], 5),
            Report::histogram(evil, "x", &[0.0, 1.0, 5.0, 9.0]),
            Report::histogram("empty", "x", &[]),
            Report::new("m", Shape::Matrix { rows: vec![evil.into(), "b".into()], columns: vec![evil.into(), "b".into()], values: vec![vec![0.0, 3.0], vec![1.0, 0.0]] }),
            Report::new("m0", Shape::Matrix { rows: vec![], columns: vec![], values: vec![] }),
            Report::new("t", Shape::Tree { root: TreeNode { label: ".".into(), size: 3.0, color: 2.0, at: None, children: vec![leaf(evil, 1.0), leaf("z", 2.0), leaf("zero", 0.0)] } }),
            Report::new("g", Shape::Graph { vertices: vec![GraphVertex { id: "a".into(), label: evil.into(), group: None }, GraphVertex { id: "b".into(), label: "b".into(), group: None }], links: vec![GraphLink { from: "a".into(), to: "b".into(), label: evil.into(), weight: 1.0 }] }),
            Report::new("s", Shape::Series { metric: "x".into(), lines: vec![SeriesLine { name: evil.into(), points: vec![(0, 1.0), (5, 3.0)] }, SeriesLine { name: "one".into(), points: vec![(2, 2.0)] }] }),
            Report::new("f", Shape::Findings { items: vec![Finding { trail: vec![Step { at: Location::of("c.ts", 2), says: evil.into() }], ..Finding::new("no-way", Severity::Error, Location::of("a b.ts", 0), evil, "x") }] }),
        ]
    }
    /// Agents split its rows at two spaces, so none may stand within a cell.
    #[test]
    fn compact_rows_keep_their_columns() {
        let r = Report::new("t", Shape::Table { columns: vec!["a".into(), "b".into(), "c".into()], rows: vec![vec![json!("x  y\n z"), json!(""), json!(3)]] });
        assert_eq!(Compact.render(&r).unwrap(), "a  b  c\nx y z  -  3\n");
        let r = Report::new("t", Shape::Table { columns: vec!["a".into()], rows: vec![] });
        assert_eq!(Compact.render(&r).unwrap(), "nothing\n");
    }
    #[test]
    fn every_supported_pair_renders_safely() {
        for r in samples() {
            for f in all().iter().filter(|f| f.supports(&r.shape)) {
                let s = f.render(&r).unwrap();
                match f.id() {
                    "json" => assert_eq!(serde_json::from_str::<Report>(&s).unwrap(), r),
                    "sarif" => { let v: Value = serde_json::from_str(&s).unwrap(); assert_eq!(v["runs"][0]["results"][0]["locations"][0]["physicalLocation"]["region"]["startLine"], 1); assert_eq!(v["runs"][0]["results"][0]["level"], "error"); }
                    "svg" => assert!(!s.contains("<b>") && !s.contains("NaN") && !s.contains("inf") && !s.contains("var("), "{s}"),
                    _ => assert!(!s.contains("NaN")),
                }
            }
        }
    }
}
