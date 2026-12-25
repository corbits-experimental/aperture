mod lab;
use lab::{sink, source};
mod session;

use session::Session;

fn main() {
    let token = source();
    let mut current = Session::new("alice", &token);
    let other = Session::new("bob", "anonymous");

    sink("auth-header", current.header());
    sink("other-header", other.header());

    let previous = current.rotate("fresh-token");
    sink("rotated-header", current.header());
    sink("revoked", previous);
}
