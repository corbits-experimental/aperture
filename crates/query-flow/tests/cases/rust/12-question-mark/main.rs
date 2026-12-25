mod lab;
use lab::{sink, source};
mod order;

use order::{parse_order, OrderError};

fn run(line: &str) -> Result<String, OrderError> {
    let order = parse_order(line)?;
    Ok(format!("{} x {}", order.quantity, order.sku))
}

fn main() {
    let sku = source();
    let good = run(&format!("{};3", sku));
    sink("confirmation", good);

    let bad_quantity = run(&format!("{};many", sku));
    sink("quantity-error", bad_quantity);

    let swapped = run(&format!("WIDGET;{}", sku));
    sink("swapped-error", swapped);

    let missing = run(&sku);
    sink("missing-error", missing);
}
