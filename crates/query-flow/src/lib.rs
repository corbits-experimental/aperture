//! `data path` and `execution path` for the query language: what the flow
//! inside each file ([`aperture_analysis_flow`]) and the links between files
//! give together. The language knows neither; it follows steps that are only
//! numbers to it, from the ones where a path can start to the ones where what
//! it looks for stands.

mod data;
mod execution;
mod files;
mod kin;
mod models;
mod given;
mod stored;

use aperture_query::vocabulary::Supplier;
use std::sync::Arc;

pub use data::Data;
pub use execution::Execution;

pub fn suppliers() -> Vec<Arc<dyn Supplier>> { vec![Arc::new(Data), Arc::new(Execution)] }

/// What `[limits]` can set here.
pub const LIMITS: &[&aperture_model::Limit] = &[&data::MOST, &data::KEPT, &data::WEAK, &data::BLIND, &data::CALLS, &stored::PLACES, &stored::ROUNDS, &stored::BACK, &files::BASES, &given::FAR, &given::EFFECTS, &given::USES, &given::CHAIN];
