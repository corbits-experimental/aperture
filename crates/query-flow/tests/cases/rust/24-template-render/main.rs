mod lab;
use lab::{sink, source};
mod template;

use std::collections::HashMap;

fn main() {
    let mut vars = HashMap::new();
    vars.insert("customer", source());
    vars.insert("product", "Standard plan".to_string());

    let subject = template::render("Your {product} receipt", &vars);
    let body = template::render("Hello {customer}, thanks for your order.", &vars);
    sink("subject", subject);
    sink("body", body);

    vars.insert("customer", "valued customer".to_string());
    let footer = template::render("Sent to {customer}", &vars);
    sink("footer", footer);
}
