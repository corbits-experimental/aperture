//! The abilities that tools are built from. Each answers one kind of question
//! about a project and knows nothing of who asks: reports, checks, the query
//! language and plugins all come here for it.
//!
//! What belongs here is what a second tool could want. What only one report
//! says, how it ranks and how it words it, belongs to that report.

pub mod connection;
pub mod coverage;
pub mod cuts;
pub mod dependence;
pub mod copies;
pub mod drift;
pub mod foreign;
pub mod layers;
pub mod offers;
pub mod pairs;
pub mod parameters;
pub mod past;
pub mod reach;
pub mod surface;
pub mod users;

pub use users::{Uses, tenths, trust};
use aperture_model::*;
use aperture_module_api::*;
use std::sync::Arc;

/// What `[limits]` can set here.
pub const LIMITS: &[&Limit] = &[&reach::DEPTH, &past::STAYS, &past::MOST, drift::LIMIT, copies::LIMIT];

/// The abilities that are worked out once for each request.
pub trait Abilities {
    /// Who depends on whom, through dynamic dispatch too.
    fn uses(&self) -> Result<Uses>;
    /// What ties files to each other and to packages, and why.
    fn ties(&self) -> Result<Arc<Vec<dependence::Tie>>>;
    /// What each package makes public, and under which names.
    fn surface(&self) -> Result<Arc<surface::Surface>>;
    /// Which lines ran in tests; an error if nothing says where that is
    /// measured.
    fn coverage(&self) -> Result<Arc<coverage::Coverage>>;
    /// Files that depend on each other, with a weight.
    fn file_links(&self) -> Result<Arc<Vec<(usize, usize, f64)>>>;
}
impl Abilities for AnalysisContext<'_> {
    fn uses(&self) -> Result<Uses> { Ok(Uses { graph: self.graph()?, dispatch: self.dispatch()? }) }
    fn ties(&self) -> Result<Arc<Vec<dependence::Tie>>> { self.kept("ties", || Ok(dependence::ties(&*self.graph()?, self.tests, self.files))) }
    fn surface(&self) -> Result<Arc<surface::Surface>> { self.kept("surface", || Ok(surface::surface(&*self.graph()?, self.files))) }
    fn coverage(&self) -> Result<Arc<coverage::Coverage>> { coverage::coverage(self) }
    fn file_links(&self) -> Result<Arc<Vec<(usize, usize, f64)>>> { self.shared("file links", || Ok(dependence::file_links(&*self.graph()?, &*self.ties()?))) }
}
