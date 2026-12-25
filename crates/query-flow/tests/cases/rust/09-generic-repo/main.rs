mod lab;
use lab::{sink, source};
mod repo;

use repo::Repository;

#[derive(Debug, Clone)]
struct Customer {
    name: String,
    tier: String,
}

fn main() {
    let mut customers = Repository::new();
    let mut tags: Repository<String> = Repository::new();

    let vip = customers.insert(Customer { name: source(), tier: "gold".into() });
    let walk_in = customers.insert(Customer { name: "Walk-in".into(), tier: "none".into() });
    let tag = tags.insert("priority".to_string());

    sink("vip-record", customers.find(vip));
    sink("walk-in-record", customers.find(walk_in));
    let label = tags.find(tag).unwrap_or_default();
    println!("tagged as {}", label);
    sink("vip-tier", customers.find(vip).map(|c| c.tier.clone()));
}
