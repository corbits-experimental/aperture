//! Aperture's own query language (experimental).
//!
//! Text becomes a tree ([`syntax`]), which is checked against the [`words`]
//! that modules supply ([`check`]) and becomes a [`Plan`].
//!
//! A [`Plan`] says what to find. It can be answered in two ways that must
//! agree: as plain logic rules ([`rules`]), which define what is correct, and
//! by operations on whole sets ([`fast`]). Neither knows anything about code:
//! that comes from [`Relation`]s, which modules supply (see [`vocabulary`]).
//!
//! Every answer says whether it is certain, because some facts are guesses.

pub mod answer;
pub mod ask;
mod compile;
mod world;
mod dependencies;
pub mod check;
pub mod fast;
pub mod net;
pub mod sets;
pub mod plan;
pub mod predicates;
pub mod project_rules;
pub mod relation;
pub mod repair;
pub mod rules;
pub mod syntax;
pub mod topics;
pub mod vocabulary;
pub mod words;

pub use ask::Ask;
pub use project_rules::QueryRules;
pub use plan::{Cond, Op, Plan, Set, Source, Test};
pub use relation::{Database, Relation, Val};
pub use sets::Found;

/// What `[limits]` can set here.
pub const LIMITS: &[&aperture_model::Limit] = &[&fast::ROWS, &syntax::DEEP, &ask::SECONDS, &ask::WHY, &ask::GUESSED];
