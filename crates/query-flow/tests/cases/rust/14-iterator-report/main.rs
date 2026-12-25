mod lab;
use lab::{sink, source};

struct Expense {
    owner: String,
    category: &'static str,
    cents: u64,
}

fn main() {
    let expenses = vec![
        Expense { owner: source(), category: "travel", cents: 12_500 },
        Expense { owner: "finance-bot".into(), category: "software", cents: 4_000 },
    ];

    let total: u64 = expenses.iter().map(|e| e.cents).sum();
    sink("total", total);

    let software_owners: Vec<&str> = expenses
        .iter()
        .filter(|e| e.category == "software")
        .map(|e| e.owner.as_str())
        .collect();
    sink("software-owners", software_owners);

    let travel = expenses
        .iter()
        .filter(|e| e.category == "travel")
        .fold(String::new(), |mut acc, e| {
            acc.push_str(&e.owner);
            acc.push(';');
            acc
        });
    sink("travel-owners", travel);
}
