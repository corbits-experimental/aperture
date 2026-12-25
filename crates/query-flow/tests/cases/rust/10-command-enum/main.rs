mod lab;
use lab::{sink, source};

#[derive(Debug)]
enum Command {
    Say(String),
    Rename { from: String, to: String },
    Quit,
}

fn parse(line: &str) -> Command {
    let mut words = line.splitn(3, ' ');
    match (words.next(), words.next(), words.next()) {
        (Some("say"), Some(first), rest) => {
            Command::Say(format!("{} {}", first, rest.unwrap_or("")))
        }
        (Some("rename"), Some(from), Some(to)) => Command::Rename {
            from: from.to_string(),
            to: to.to_string(),
        },
        _ => Command::Quit,
    }
}

fn main() {
    let new_name = source();
    let line = format!("rename draft {}", new_name);
    let (from, to) = match parse(&line) {
        Command::Rename { from, to } => (from, to),
        _ => (String::new(), String::new()),
    };
    sink("old-name", from);
    sink("new-name", to);
    let fallback = parse(&new_name);
    sink("fallback-command", fallback);
}
