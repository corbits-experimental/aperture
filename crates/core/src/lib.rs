//! The abilities that tools are built from. Each answers one kind of question
//! about a project and knows nothing of who asks: reports, checks, the query
//! language and plugins all come here for it.
//!
//! What belongs here is what a second tool could want. What only one report
//! says, how it ranks and how it words it, belongs to that report.

pub mod dependence;
pub mod reach;
pub mod users;

pub use users::{Uses, tenths, trust};
use aperture_model::*;
use aperture_module_api::*;
use std::sync::Arc;

/// What `[limits]` can set here.
pub const LIMITS: &[&Limit] = &[&reach::DEPTH];

/// The abilities that are worked out once for each request.
pub trait Abilities {
    /// Who depends on whom, through dynamic dispatch too.
    fn uses(&self) -> Result<Uses>;
    /// Files that depend on each other; see `dependence`.
    fn file_links(&self) -> Result<Arc<Vec<(usize, usize, f64)>>>;
}
impl Abilities for AnalysisContext<'_> {
    fn uses(&self) -> Result<Uses> { Ok(Uses { graph: self.graph()?, dispatch: self.dispatch()? }) }
    fn file_links(&self) -> Result<Arc<Vec<(usize, usize, f64)>>> { self.shared("file links", || Ok(dependence::file_links(&*self.graph()?, self.tests))) }
}
