mod lab;
use lab::{sink, source};

#[derive(Debug, PartialEq)]
enum Role {
    Admin,
    Viewer,
}

fn choose<'a>(role: &Role, full: &'a str, summary: &'a str) -> &'a str {
    match role {
        Role::Admin => full,
        Role::Viewer => summary,
    }
}

fn main() {
    let salary = source();
    let summary = "figures hidden";

    sink("admin-view", choose(&Role::Admin, &salary, summary));
    sink("viewer-view", choose(&Role::Viewer, &salary, summary));

    let matches_policy = salary == "0";
    sink("policy-flag", matches_policy);

    let mut export = salary.clone();
    if Role::Viewer == Role::Admin {
        export = summary.to_owned();
    }
    sink("export", export);
}
