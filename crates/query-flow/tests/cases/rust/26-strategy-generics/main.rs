mod lab;
use lab::{sink, source};

trait Formatter {
    fn format(&self, value: &str) -> String;
}

struct Plain;
struct Masked;

impl Formatter for Plain {
    fn format(&self, value: &str) -> String {
        value.to_string()
    }
}

impl Formatter for Masked {
    fn format(&self, value: &str) -> String {
        "*".repeat(value.len())
    }
}

fn export<F: Formatter>(formatter: &F, value: &str) -> String {
    format!("account={}", formatter.format(value))
}

fn main() {
    let account = source();
    sink("admin-export", export(&Plain, &account));
    sink("support-export", export(&Masked, &account));
}
