mod lab;
use lab::{sink, source};
mod dto;

use dto::{PublicUser, StoredUser};

fn main() {
    let stored = StoredUser {
        id: 42,
        display: "Sam".to_string(),
        recovery_phrase: source(),
    };

    sink("stored-debug", &stored.recovery_phrase);
    let public: PublicUser = stored.into();
    sink("public-view", &public);
    let label = String::from(public);
    sink("label", label);
}
