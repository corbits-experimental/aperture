mod lab;
use lab::{sink, source};
mod inventory;

use inventory::Inventory;

fn main() {
    let mut stock = Inventory::default();
    let supplier = source();
    stock.add("bolts", "Acme", 40);
    stock.add("gears", &supplier, 7);
    stock.add("bolts", "Globex", 10);

    sink("gear-suppliers", stock.suppliers("gears"));
    sink("bolt-suppliers", stock.suppliers("bolts"));
    sink("gear-count", stock.count("gears"));
}
