//! Numbers about a whole project that mean the same in every version of it.
//!
//! A rank inside one version, such as a risk score, cannot say whether another
//! version is better. These can. `[[measure]]` in `aperture.toml` adds more.

use crate::*;

/// Which way is an improvement?
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Better { Lower, Higher, Neither }
#[derive(Clone, Debug)]
pub struct MeasureInfo { pub id: String, pub label: String, pub better: Better, /// A part of a whole, from 0 to 1.
    pub share: bool }
impl MeasureInfo {
    pub fn count(id: &str, label: &str, better: Better) -> Self { MeasureInfo { id: id.into(), label: label.into(), better, share: false } }
    pub fn share(id: &str, label: &str, better: Better) -> Self { MeasureInfo { share: true, ..Self::count(id, label, better) } }
}
pub trait ProjectMeasure: Send + Sync {
    fn info(&self, limits: &Limits) -> MeasureInfo;
    /// `None` if it cannot be told here.
    fn value(&self, cx: &AnalysisContext) -> Result<Option<f64>>;
}
/// One made of two functions.
struct Plain(fn(&Limits) -> MeasureInfo, fn(&AnalysisContext) -> Result<Option<f64>>);
impl ProjectMeasure for Plain {
    fn info(&self, limits: &Limits) -> MeasureInfo { (self.0)(limits) }
    fn value(&self, cx: &AnalysisContext) -> Result<Option<f64>> { (self.1)(cx) }
}
pub fn measure(info: fn(&Limits) -> MeasureInfo, value: fn(&AnalysisContext) -> Result<Option<f64>>) -> Arc<dyn ProjectMeasure> { Arc::new(Plain(info, value)) }
