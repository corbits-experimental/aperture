mod lab;
use lab::{sink, source};
mod notify;

use notify::{Email, Notifier, Pager};

fn main() {
    let incident = source();
    let channels: Vec<Box<dyn Notifier>> = vec![
        Box::new(Email { address: "ops@example.com".into() }),
        Box::new(Pager { code: 911 }),
    ];

    let outbox: Vec<String> = channels.iter().map(|c| c.compose(&incident)).collect();
    sink("email-body", &outbox[0]);
    sink("pager-body", &outbox[1]);
}
