mod lab;
use lab::{sink, source};

fn render(level: &str, message: &str) -> String {
    format!("[{:<5}] {}", level, message)
}

fn redact(line: &str, secret: &str) -> String {
    line.replace(secret, "****")
}

fn main() {
    let api_key = source();
    let startup = render("INFO", "service started");
    let failure = render("ERROR", &format!("rejected key {}", api_key));
    let public = redact(&failure, &api_key);

    let mut report = String::new();
    for line in [&startup, &public] {
        report.push_str(line);
        report.push('\n');
    }
    sink("startup-line", &startup);
    sink("failure-line", &failure);
    sink("public-report", &report);

    report.push_str(&failure);
    sink("internal-report", &report);
}
