pub trait Notifier {
    fn compose(&self, detail: &str) -> String;
}

pub struct Email {
    pub address: String,
}

pub struct Pager {
    pub code: u16,
}

impl Notifier for Email {
    fn compose(&self, detail: &str) -> String {
        format!("To: {}\n\nIncident: {}", self.address, detail)
    }
}

impl Notifier for Pager {
    fn compose(&self, detail: &str) -> String {
        let severity = if detail.len() > 40 { "high" } else { "low" };
        format!("{}: severity {}", self.code, severity)
    }
}
