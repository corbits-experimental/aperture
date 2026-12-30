//! Core data types. No I/O and no backend types live here.

pub mod annotation;
pub mod code_graph;
pub mod dispatch;
pub mod facts;
pub mod graph;
pub mod id;
pub mod limits;
pub mod names;
pub use names::nearest;
pub mod predicate;
pub use predicate::*;
pub mod report;
pub mod semantics;
pub mod sheet;
mod signatures;
pub mod progress;

pub use annotation::*;
pub use code_graph::{CodeGraph, Edge, Node};
pub use dispatch::Dispatch;
pub use facts::*;
pub use graph::*;
pub use id::*;
pub use limits::{Limit, Limits};
pub use report::*;
pub use semantics::*;
pub use progress::Progress;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("{context}: {message}")]
    Backend { context: &'static str, message: String },
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("not supported: {0}")]
    Unsupported(String),
}

impl Error {
    pub fn backend(context: &'static str, e: impl std::fmt::Display) -> Self {
        Error::Backend { context, message: e.to_string() }
    }
    pub fn invalid(m: impl Into<String>) -> Self {
        Error::Invalid(m.into())
    }
    pub fn not_found(m: impl Into<String>) -> Self {
        Error::NotFound(m.into())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
