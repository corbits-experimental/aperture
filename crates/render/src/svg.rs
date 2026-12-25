//! Static charts. Colors come from one validated palette with separate light
//! and dark steps; every mark carries a `<title>`, shown on hover.

use crate::{num, range};
use aperture_model::*;
use aperture_module_api::Renderer;
use std::fmt::Write;

pub struct Svg;
/// Name, light, dark.
const COLORS: [(&str, &str, &str); 21] = [
    ("s", "#fff", "#191919"),
    ("t", "#191919", "#efefef"),
    ("m", "#666", "#9c9c9c"),
    ("g", "#e4e4e4", "#383838"),
    ("c1", "#257de0", "#338ced"),
    ("c2", "#f47230", "#e76624"),
    ("c3", "#00b894", "#00a888"),
    ("c4", "#f2a600", "#d28e05"),
    ("c5", "#ee7fac", "#e24d8b"),
    ("c6", "#008a17", "#0aac23"),
    ("c7", "#6a4ce2", "#9887ef"),
    ("c8", "#ec4647", "#eb6263"),
    ("q0", "#efefef", "#262626"),
    ("q1", "#cce3fd", "#0e3d7e"),
    ("q2", "#9dc8f7", "#1757ac"),
    ("q3", "#6aabf1", "#2370cd"),
    ("q4", "#338ced", "#338ced"),
    ("q5", "#2370cd", "#84b9f3"),
    ("q6", "#0e3d7e", "#cce3fd"),
    ("l", "#191919", "#fff"),
    ("h", "#fff", "#191919"),
];
/// Colors are written out, not left as CSS variables, which rsvg, ImageMagick
/// and most converters do not know: they would paint everything black.
fn style() -> String {
    let rules = |dark: bool| {
        let c = |n: &str| COLORS.iter().find(|c| c.0 == n).map_or("", |c| if dark { c.2 } else { c.1 });
        let mut o = format!("svg{{background:{}}}text{{fill:{}}}.m{{fill:{}}}.g{{stroke:{}}}.bar{{fill:{}}}.q0,.q1,.q2,.q3{{fill:{}}}.q4,.q5,.q6{{fill:{}}}", c("s"), c("t"), c("m"), c("g"), c("c1"), c("l"), c("h"));
        for (n, ..) in COLORS { let _ = write!(o, ".f-{n}{{fill:{0}}}.s-{n}{{stroke:{0}}}", c(n)); }
        o
    };
    format!("<style>svg{{font:12px system-ui,sans-serif}}.b{{font-size:15px;font-weight:600}}.g{{stroke-width:1}}{}@media(prefers-color-scheme:dark){{{}}}</style>", rules(false), rules(true))
}

fn esc(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\n', " ") }
/// Shorten to a pixel width; keeps the end, where file names differ.
fn fit(s: &str, px: f64) -> String {
    let n = (px / 6.6) as usize;
    let c: Vec<char> = s.chars().collect();
    if c.len() <= n { s.into() } else if n < 3 { String::new() } else { format!("…{}", c[c.len() - n + 1..].iter().collect::<String>()) }
}
/// Zero has its own step; the rest is a log scale, as counts have long tails.
fn step(v: f64, max: f64) -> usize { if v <= 0.0 || max <= 0.0 { 0 } else { (1.0 + (v.ln_1p() / max.ln_1p() * 5.0).round()) as usize } }
fn nice(max: f64) -> f64 {
    if max <= 0.0 { return 1.0; }
    let p = 10f64.powf((max / 4.0).log10().floor());
    [1.0, 2.0, 5.0, 10.0].into_iter().map(|m| m * p).find(|s| s * 4.0 >= max).unwrap_or(10.0 * p)
}
fn compact(v: f64) -> String { if v.abs() >= 1e6 { format!("{}M", num((v / 1e5).round() / 10.0)) } else if v.abs() >= 1e4 { format!("{}K", num((v / 100.0).round() / 10.0)) } else { num(v) } }

impl Renderer for Svg {
    fn id(&self) -> &'static str { "svg" }
    fn supports(&self, s: &Shape) -> bool { matches!(s, Shape::Ranking { .. } | Shape::Histogram { .. } | Shape::Matrix { .. } | Shape::Tree { .. } | Shape::Series { .. }) }
    fn render(&self, r: &Report) -> Result<String> {
        let mut o = String::new();
        let (w, h) = match &r.shape {
            Shape::Ranking { items, .. } => ranking(&mut o, items),
            Shape::Histogram { metric, buckets } => histogram(&mut o, metric, buckets),
            Shape::Matrix { rows, columns, values } => matrix(&mut o, rows, columns, values),
            Shape::Tree { root } => treemap(&mut o, root),
            Shape::Series { lines, .. } => series(&mut o, lines),
            _ => return Err(Error::invalid("svg cannot show this shape")),
        };
        let mut notes = r.notes.clone();
        if r.omitted > 0 { notes.push(format!("{} more not shown.", r.omitted)); }
        let mut y = h + 18.0;
        for n in &notes {
            // Wrap by words; SVG has no line breaking of its own.
            let mut l = String::new();
            for word in n.split(' ') {
                if (l.len() + word.len()) as f64 * 6.4 > w - 32.0 { let _ = write!(o, "<text class=\"m\" x=\"16\" y=\"{y}\">{}</text>", esc(&l)); y += 16.0; l.clear(); }
                if !l.is_empty() { l.push(' '); }
                l.push_str(word);
            }
            let _ = write!(o, "<text class=\"m\" x=\"16\" y=\"{y}\">{}</text>", esc(&l));
            y += 16.0;
        }
        Ok(format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {y}\" width=\"{w}\" height=\"{y}\" role=\"img\" aria-label=\"{0}\">{1}<rect class=\"f-s\" width=\"{w}\" height=\"{y}\"/><text class=\"b\" x=\"16\" y=\"26\">{0}</text>{o}</svg>\n", esc(&r.title), style()))
    }
}

fn ranking(o: &mut String, items: &[RankItem]) -> (f64, f64) {
    let max = items.iter().map(|i| i.value).fold(0.0, f64::max).max(1e-9);
    for (i, it) in items.iter().enumerate() {
        let y = 44.0 + i as f64 * 22.0;
        let w = (it.value.max(0.0) / max * 420.0).max(1.0);
        let _ = write!(o, "<g><title>{}: {}\n{}:{}</title><rect x=\"0\" y=\"{y}\" width=\"800\" height=\"22\" fill=\"transparent\"/><text x=\"290\" y=\"{}\" text-anchor=\"end\">{}</text>{}<text class=\"m\" x=\"{}\" y=\"{}\">{}</text></g>",
            esc(&it.label), num(it.value), esc(&it.at.path), it.at.line, y + 15.0, esc(&fit(&it.label, 270.0)), hbar(300.0, y + 4.0, w, 14.0), 306.0 + w, y + 15.0, num(it.value));
    }
    (800.0, 44.0 + items.len() as f64 * 22.0)
}
/// Square at the baseline, rounded at the data end.
fn hbar(x: f64, y: f64, w: f64, h: f64) -> String {
    let r = 4f64.min(w);
    format!("<path class=\"bar\" d=\"M{x} {y}h{}q{r} 0 {r} {r}v{}q0 {r} -{r} {r}h-{}z\"/>", w - r, h - 2.0 * r, w - r)
}
fn histogram(o: &mut String, metric: &str, b: &[Bucket]) -> (f64, f64) {
    let max = b.iter().map(|b| b.count).max().unwrap_or(0) as f64;
    let (st, base) = (nice(max), 260.0);
    let top = st * (max / st).ceil().max(1.0);
    let mut v = 0.0;
    while v <= top { let y = base - v / top * 200.0; let _ = write!(o, "<line class=\"g\" x1=\"60\" x2=\"780\" y1=\"{y}\" y2=\"{y}\"/><text class=\"m\" x=\"52\" y=\"{}\" text-anchor=\"end\">{}</text>", y + 4.0, compact(v)); v += st; }
    let slot = 720.0 / b.len().max(1) as f64;
    for (i, x) in b.iter().enumerate() {
        let h = x.count as f64 / top * 200.0;
        let w = (slot - 2.0).min(24.0);
        let (l, r) = (60.0 + slot * (i as f64 + 0.5) - w / 2.0, 4f64.min(h));
        let _ = write!(o, "<g><title>{}: {}</title><rect x=\"{}\" y=\"60\" width=\"{slot}\" height=\"200\" fill=\"transparent\"/><path class=\"bar\" d=\"M{l} {base}v-{}q0 -{r} {r} -{r}h{}q{r} 0 {r} {r}v{}z\"/><text class=\"m\" x=\"{}\" y=\"276\" text-anchor=\"middle\">{}</text></g>", range(x), x.count, 60.0 + slot * i as f64, h - r, w - 2.0 * r, h - r, l + w / 2.0, range(x));
    }
    let _ = write!(o, "<text class=\"m\" x=\"420\" y=\"296\" text-anchor=\"middle\">{}</text>", esc(metric));
    (800.0, 300.0)
}
fn legend(o: &mut String, x: f64, y: f64, max: f64) {
    let _ = write!(o, "<text class=\"m\" x=\"{}\" y=\"{}\" text-anchor=\"end\">0</text>", x - 4.0, y + 10.0);
    for i in 0..7 { let _ = write!(o, "<rect x=\"{}\" y=\"{y}\" width=\"16\" height=\"12\" class=\"f-q{i}\"/>", x + i as f64 * 18.0); }
    let _ = write!(o, "<text class=\"m\" x=\"{}\" y=\"{}\">{} (log)</text>", x + 130.0, y + 10.0, compact(max));
}
fn matrix(o: &mut String, rows: &[String], cols: &[String], v: &[Vec<f64>]) -> (f64, f64) {
    let max = v.iter().flatten().copied().fold(0.0, f64::max);
    let c = (640.0 / cols.len().max(1) as f64).clamp(12.0, 34.0);
    let lw = (rows.iter().map(|r| r.chars().count()).max().unwrap_or(0) as f64 * 6.6 + 12.0).min(260.0);
    let top = 60.0 + (cols.iter().map(|r| r.chars().count()).max().unwrap_or(0) as f64 * 5.0).min(180.0);
    let w = (lw + 32.0 + cols.len() as f64 * c + 130.0).max(420.0);
    legend(o, w - 200.0, 34.0, max);
    for (j, n) in cols.iter().enumerate() { let x = 16.0 + lw + (j as f64 + 0.6) * c; let _ = write!(o, "<text class=\"m\" transform=\"translate({x} {}) rotate(-45)\">{}</text>", top - 4.0, esc(&fit(n, 230.0))); }
    for (i, n) in rows.iter().enumerate() {
        let y = top + i as f64 * c;
        let _ = write!(o, "<text x=\"{}\" y=\"{}\" text-anchor=\"end\">{}</text>", 10.0 + lw, y + c / 2.0 + 4.0, esc(&fit(n, lw)));
        for (j, m) in cols.iter().enumerate() {
            let (x, q) = (16.0 + lw + j as f64 * c, v[i][j]);
            let s = step(q, max);
            let _ = write!(o, "<g><title>{} → {}: {}</title><rect x=\"{x}\" y=\"{y}\" width=\"{}\" height=\"{}\" rx=\"2\" class=\"f-q{s}\"/>", esc(n), esc(m), num(q), c - 2.0, c - 2.0);
            let t = compact(q);
            if q > 0.0 && t.len() as f64 * 7.0 + 6.0 < c { let _ = write!(o, "<text class=\"q{s}\" x=\"{}\" y=\"{}\" text-anchor=\"middle\">{t}</text>", x + c / 2.0 - 1.0, y + c / 2.0 + 3.0); }
            o.push_str("</g>");
        }
    }
    (w, top + rows.len() as f64 * c)
}
fn treemap(o: &mut String, root: &TreeNode) -> (f64, f64) {
    fn leaves(t: &TreeNode) -> f64 { if t.children.is_empty() { t.color } else { t.children.iter().map(leaves).fold(0.0, f64::max) } }
    fn size(t: &TreeNode) -> f64 { if t.children.is_empty() { t.size.max(0.0) } else { t.children.iter().map(size).sum() } }
    let max = leaves(root);
    legend(o, 780.0, 14.0, max);
    fn draw(o: &mut String, t: &TreeNode, path: &str, (x, y, w, h): (f64, f64, f64, f64), max: f64, depth: usize) {
        if w < 2.0 || h < 2.0 { return; }
        let name = if path.is_empty() || path == "." { t.label.clone() } else { format!("{path}/{}", t.label) };
        if t.children.is_empty() {
            let s = step(t.color, max);
            let _ = write!(o, "<g><title>{}\nsize {}, color {}</title><rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{:.1}\" height=\"{:.1}\" rx=\"2\" class=\"f-q{s}\"/>", esc(&name), num(t.size), num(t.color), (w - 2.0).max(0.5), (h - 2.0).max(0.5));
            if h > 18.0 && t.label.chars().count() as f64 * 7.0 + 12.0 < w { let _ = write!(o, "<text class=\"q{s}\" x=\"{:.1}\" y=\"{:.1}\">{}</text>", x + 5.0, y + 14.0, esc(&t.label)); }
            o.push_str("</g>");
            return;
        }
        let (mut x, mut y, mut w, mut h) = (x, y, w, h);
        if depth > 0 && h > 34.0 && w > 50.0 {
            let _ = write!(o, "<text class=\"m\" x=\"{:.1}\" y=\"{:.1}\">{}</text>", x + 3.0, y + 12.0, esc(&fit(&t.label, w - 8.0)));
            y += 16.0;
            h -= 18.0;
            x += 2.0;
            w -= 4.0;
        }
        // Squarified: grow a row while its worst aspect ratio improves.
        let mut kids: Vec<(&TreeNode, f64)> = t.children.iter().map(|c| (c, size(c))).filter(|c| c.1 > 0.0).collect();
        kids.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.label.cmp(&b.0.label)));
        let total: f64 = kids.iter().map(|k| k.1).sum();
        let scale = w * h / total.max(1e-9);
        let mut i = 0;
        while i < kids.len() {
            let side = w.min(h).max(1e-6);
            let worst = |r: &[(&TreeNode, f64)]| { let s: f64 = r.iter().map(|k| k.1 * scale).sum(); r.iter().map(|k| { let a = k.1 * scale; (side * side * a / (s * s)).max(s * s / (side * side * a)) }).fold(0.0, f64::max) };
            let mut j = i + 1;
            while j < kids.len() && worst(&kids[i..=j]) <= worst(&kids[i..j]) { j += 1; }
            let s: f64 = kids[i..j].iter().map(|k| k.1 * scale).sum();
            let thick = s / side;
            let mut p = 0.0;
            for k in &kids[i..j] {
                let len = k.1 * scale / thick.max(1e-9);
                let b = if w >= h { (x, y + p, thick, len) } else { (x + p, y, len, thick) };
                draw(o, k.0, &name, b, max, depth + 1);
                p += len;
            }
            if w >= h { x += thick; w -= thick; } else { y += thick; h -= thick; }
            i = j;
        }
    }
    draw(o, root, "", (16.0, 40.0, 968.0, 600.0), max, 0);
    (1000.0, 640.0)
}
fn series(o: &mut String, lines: &[SeriesLine]) -> (f64, f64) {
    // Eight hues are told apart reliably; more lines would need other views.
    let shown = &lines[..lines.len().min(8)];
    let pts = || shown.iter().flat_map(|l| &l.points);
    let (a, b) = (pts().map(|p| p.0).min().unwrap_or(0), pts().map(|p| p.0).max().unwrap_or(1));
    let max = pts().map(|p| p.1).fold(0.0, f64::max);
    let min = pts().map(|p| p.1).fold(0.0, f64::min);
    let st = nice(max - min);
    let (lo, hi) = ((min / st).floor() * st, ((max / st).ceil() * st).max((min / st).floor() * st + st));
    let sx = |t: i64| 70.0 + (t - a) as f64 / (b - a).max(1) as f64 * 650.0;
    let sy = |v: f64| 270.0 - (v - lo) / (hi - lo) * 220.0;
    let mut v = lo;
    while v <= hi + st * 0.01 { let y = sy(v); let _ = write!(o, "<line class=\"g\" x1=\"70\" x2=\"720\" y1=\"{y:.1}\" y2=\"{y:.1}\"/><text class=\"m\" x=\"62\" y=\"{:.1}\" text-anchor=\"end\">{}</text>", y + 4.0, compact(v)); v += st; }
    let _ = write!(o, "<text class=\"m\" x=\"70\" y=\"290\">{a}</text><text class=\"m\" x=\"720\" y=\"290\" text-anchor=\"end\">{b}</text><text class=\"m\" x=\"395\" y=\"290\" text-anchor=\"middle\">commit</text>");
    for (i, l) in shown.iter().enumerate() {
        let d: Vec<String> = l.points.iter().map(|p| format!("{:.1} {:.1}", sx(p.0), sy(p.1))).collect();
        let c = i + 1;
        let _ = write!(o, "<g><title>{}</title><polyline points=\"{}\" fill=\"none\" stroke-width=\"2\" stroke-linejoin=\"round\" stroke-linecap=\"round\" class=\"s-c{c}\"/>", esc(&l.name), d.join(" "));
        if let Some(p) = l.points.last() { let _ = write!(o, "<circle cx=\"{:.1}\" cy=\"{:.1}\" r=\"4\" stroke-width=\"2\" class=\"f-c{c} s-s\"/>", sx(p.0), sy(p.1)); if shown.len() == 1 { let _ = write!(o, "<text x=\"{:.1}\" y=\"{:.1}\">{}</text>", sx(p.0) + 8.0, sy(p.1) + 4.0, compact(p.1)); } }
        for p in l.points.iter().step_by((l.points.len() / 200).max(1)) { let _ = write!(o, "<circle cx=\"{:.1}\" cy=\"{:.1}\" r=\"6\" fill=\"transparent\"><title>{} at {}: {}</title></circle>", sx(p.0), sy(p.1), esc(&l.name), p.0, num(p.1)); }
        o.push_str("</g>");
    }
    let mut y = 300.0;
    if shown.len() > 1 { for (i, l) in shown.iter().enumerate() { y += 18.0; let _ = write!(o, "<rect x=\"70\" y=\"{}\" width=\"12\" height=\"12\" rx=\"2\" class=\"f-c{}\"/><text x=\"88\" y=\"{y}\">{} ({})</text>", y - 10.0, i + 1, esc(&fit(&l.name, 600.0)), compact(l.points.last().map_or(0.0, |p| p.1))); } }
    (800.0, y + 4.0)
}
