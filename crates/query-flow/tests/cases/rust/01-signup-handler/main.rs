mod lab;
use lab::{sink, source};

struct SignupForm {
    username: String,
    email: String,
    referral: Option<String>,
}

struct Account {
    handle: String,
    contact: String,
    welcome: String,
}

fn register(form: &SignupForm) -> Account {
    let handle = form.username.trim().to_lowercase();
    let contact = form.email.trim().to_string();
    let welcome = format!("Welcome aboard, {}!", handle);
    Account { handle, contact, welcome }
}

fn main() {
    let form = SignupForm {
        username: format!("  {} ", source()),
        email: "new.user@example.com".to_string(),
        referral: None,
    };
    let account = register(&form);
    sink("welcome-banner", &account.welcome);
    sink("contact-address", &account.contact);
    let referrer = form.referral.unwrap_or_else(|| "organic".to_string());
    sink("referrer", referrer);
    sink("audit-handle", &account.handle);
}
