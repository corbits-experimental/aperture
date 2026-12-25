mod lab;
use lab::{sink, source};

#[derive(Clone, Debug)]
struct Document {
    title: String,
    body: String,
}

fn main() {
    let mut doc = Document {
        title: "Untitled".to_string(),
        body: String::new(),
    };
    let mut history = vec![doc.clone()];

    doc.body = source();
    history.push(doc.clone());
    doc.body = "Rewritten from scratch".to_string();

    sink("current", &doc);
    sink("restore-point", &history[1]);
    if let Some(last) = history.pop() {
        sink("undo-target", last.body);
    }
    sink("remaining", history);
}
