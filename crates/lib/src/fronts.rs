//! Limits of the programs that put this library to use. They are declared
//! here, not there, so that one `aperture.toml` is right or wrong for all.

use aperture_model::Limit;

pub const REQUEST: Limit = Limit::new("request_mb", 64, "The longest request that a server reads.").within(1, 10_000);
pub const ANSWER: Limit = Limit::new("answer_bytes", 40_000, "The longest answer to an agent; what is left out comes with a cursor.").within(2_000, 1_000_000_000);
/// Sessions often end together, but a request that crashes its owner must not
/// take down every process.
pub const TRIES: Limit = Limit::new("server_tries", 8, "Servers that one request is sent to when each ends before it answers.").within(1, 1_000);
pub const WAIT: Limit = Limit::new("wait_seconds", 120, "How long to wait for another process that uses the index.").within(0, 1_000_000);
pub const REST: Limit = Limit::new("indexer_rest", 5, "How many times as long as it ran an indexer rests before it runs again.").within(0, 10_000);
pub const RETRY: Limit = Limit::new("indexer_retry_seconds", 600, "How long an indexer rests after it failed.");
pub const IDLE: Limit = Limit::new("idle_seconds", 120, "After how long without a question a server frees what it worked out for the last ones.").within(1, 1_000_000);
pub const LIMITS: &[&Limit] = &[&IDLE, &REQUEST, &ANSWER, &TRIES, &WAIT, &REST, &RETRY];
