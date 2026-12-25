use std::collections::{BTreeMap, HashMap};

#[derive(Default)]
pub struct Inventory {
    counts: BTreeMap<String, u32>,
    suppliers: HashMap<String, Vec<String>>,
}

impl Inventory {
    pub fn add(&mut self, item: &str, supplier: &str, quantity: u32) {
        *self.counts.entry(item.to_string()).or_insert(0) += quantity;
        self.suppliers
            .entry(item.to_string())
            .or_default()
            .push(supplier.to_string());
    }

    pub fn suppliers(&self, item: &str) -> Vec<String> {
        self.suppliers.get(item).cloned().unwrap_or_default()
    }

    pub fn count(&self, item: &str) -> u32 {
        self.counts.get(item).copied().unwrap_or(0)
    }
}
