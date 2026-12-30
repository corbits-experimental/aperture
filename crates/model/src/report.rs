use crate::NodeId;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A place a report item points to.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Location {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<NodeId>,
    pub path: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub line: u32,
}
fn is_zero(n: &u32) -> bool {
    *n == 0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RankItem {
    pub label: String,
    pub value: f64,
    pub at: Location,
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub extra: serde_json::Map<String, Value>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bucket { pub from: f64, pub to: f64, pub count: u64 }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TreeNode {
    pub label: String,
    #[serde(default)]
    pub size: f64,
    #[serde(default)]
    pub color: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Location>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<TreeNode>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GraphVertex { pub id: String, pub label: String, #[serde(default, skip_serializing_if = "Option::is_none")] pub group: Option<String> }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GraphLink { pub from: String, pub to: String, #[serde(default)] pub label: String, #[serde(default)] pub weight: f64 }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SeriesLine { pub name: String, pub points: Vec<(i64, f64)> }
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity { Note, Warning, Error }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub rule: String,
    pub severity: Severity,
    pub message: String,
    pub at: Location,
    /// Identity that survives line shifts, used by baselines.
    #[serde(default)]
    pub fingerprint: String,
    /// How it comes about, step by step, such as the way that data takes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trail: Vec<Step>,
    /// It rests on a guess.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub guessed: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step { pub at: Location, pub says: String }
impl Finding {
    pub fn new(rule: impl Into<String>, severity: Severity, at: Location, message: impl Into<String>, fingerprint: impl Into<String>) -> Self {
        Finding { rule: rule.into(), severity, message: message.into(), at, fingerprint: fingerprint.into(), trail: vec![], guessed: false }
    }
}

/// The small set of shapes every analysis result takes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum Shape {
    Table { columns: Vec<String>, rows: Vec<Vec<Value>> },
    Ranking { metric: String, items: Vec<RankItem> },
    Histogram { metric: String, buckets: Vec<Bucket> },
    Matrix { rows: Vec<String>, columns: Vec<String>, values: Vec<Vec<f64>> },
    Tree { root: TreeNode },
    Graph { vertices: Vec<GraphVertex>, links: Vec<GraphLink> },
    Series { metric: String, lines: Vec<SeriesLine> },
    Findings { items: Vec<Finding> },
    /// Several results that answer one question together.
    Sections { sections: Vec<Report> },
}
impl Shape {
    /// Does it show nothing?
    pub fn is_empty(&self) -> bool {
        match self {
            Shape::Table { rows, .. } => rows.is_empty(),
            Shape::Ranking { items, .. } => items.is_empty(),
            Shape::Histogram { buckets, .. } => buckets.is_empty(),
            Shape::Matrix { rows, .. } => rows.is_empty(),
            Shape::Tree { root } => root.children.is_empty(),
            Shape::Graph { vertices, .. } => vertices.is_empty(),
            Shape::Series { lines, .. } => lines.is_empty(),
            Shape::Findings { items } => items.is_empty(),
            Shape::Sections { sections } => sections.iter().all(|s| s.shape.is_empty()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub title: String,
    #[serde(flatten)]
    pub shape: Shape,
    /// Rows cut by a limit. Zero means the result is complete.
    #[serde(default)]
    pub omitted: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// The one question that this answer raises, if a fact in it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<Next>,
}
/// An analysis worth running after this one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Next {
    pub analysis: String,
    #[serde(default)]
    pub params: serde_json::Map<String, Value>,
    pub why: String,
}
impl std::fmt::Display for Next {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "next: aperture analyze {}", self.analysis)?;
        for (k, v) in &self.params {
            let v = v.as_str().map_or(v.to_string(), str::to_string);
            if v.chars().all(|c| c.is_alphanumeric() || "-_./:@~^".contains(c)) { write!(f, " {k}={v}")? } else { write!(f, " '{k}={}'", v.replace('\'', "'\\''"))? }
        }
        write!(f, "   {}", self.why)
    }
}
impl Location { pub fn of(path: impl Into<String>, line: u32) -> Self { Location { id: None, path: path.into(), line } } }
/// The first of all items in this order, and how many others there are.
fn first<T>(items: impl IntoIterator<Item = T>, limit: usize, order: impl Fn(&T, &T) -> std::cmp::Ordering) -> (Vec<T>, u64) {
    let (mut kept, mut left) = (vec![], 0);
    let mut cut = |kept: &mut Vec<T>| { kept.sort_by(&order); left += kept.len().saturating_sub(limit) as u64; kept.truncate(limit); };
    for x in items { kept.push(x); if kept.len() >= limit.saturating_mul(2).saturating_add(1_000) { cut(&mut kept); } }
    cut(&mut kept);
    (kept, left)
}
impl Report {
    pub fn new(title: impl Into<String>, shape: Shape) -> Self {
        Report { title: title.into(), shape, omitted: 0, notes: vec![], next: None }
    }
    pub fn next(mut self, analysis: &str, params: &[(&str, &str)], why: &str) -> Self {
        self.next = Some(Next { analysis: analysis.into(), params: params.iter().map(|(k, v)| (k.to_string(), (*v).into())).collect(), why: why.into() });
        self
    }
    pub fn note(mut self, n: impl Into<String>) -> Self {
        self.notes.push(n.into());
        self
    }
    /// Highest first; ties are broken by label so output is stable. Give the
    /// items one by one if there are many: only `limit` of them are kept.
    pub fn ranking(title: &str, metric: &str, items: impl IntoIterator<Item = RankItem>, limit: usize) -> Self {
        let (items, omitted) = first(items, limit, |a, b| b.value.total_cmp(&a.value).then_with(|| a.label.cmp(&b.label)).then_with(|| a.at.path.cmp(&b.at.path)).then_with(|| (a.at.line, a.at.id).cmp(&(b.at.line, b.at.id))));
        Report { omitted, ..Report::new(title, Shape::Ranking { metric: metric.into(), items }) }
    }
    /// Worst first, then in reading order, with ties broken completely.
    pub fn findings(title: &str, items: impl IntoIterator<Item = Finding>, limit: usize) -> Self {
        let (items, omitted) = first(items, limit, |a, b| b.severity.cmp(&a.severity).then_with(|| (&a.at.path, a.at.line, &a.rule, &a.message, a.at.id).cmp(&(&b.at.path, b.at.line, &b.rule, &b.message, b.at.id))));
        Report { omitted, ..Report::new(title, Shape::Findings { items }) }
    }
    /// Buckets double in width: code metrics have long tails.
    pub fn histogram(title: &str, metric: &str, values: &[f64]) -> Self {
        let max = values.iter().copied().fold(0.0, f64::max);
        let mut buckets = Vec::new();
        let (mut from, mut to) = (0.0, 1.0);
        loop {
            let count = values.iter().filter(|v| **v >= from && **v < to).count() as u64;
            buckets.push(Bucket { from, to, count });
            if to > max {
                break;
            }
            from = to;
            to *= 2.0;
        }
        Report::new(title, Shape::Histogram { metric: metric.into(), buckets })
    }
}

/// UTC calendar date of a Unix timestamp in seconds.
pub fn date(t: i64) -> String {
    let z = t.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{m:02}-{:02}", yoe + era * 400 + (m <= 2) as i64, doy - (153 * mp + 2) / 5 + 1)
}

#[cfg(test)]
mod calendar_tests {
    use super::date;
    #[test]
    fn utc_dates_across_epoch_and_leap_years() {
        assert_eq!(date(-1),"1969-12-31");
        assert_eq!(date(0),"1970-01-01");
        assert_eq!(date(951_782_400),"2000-02-29");
    }
}
