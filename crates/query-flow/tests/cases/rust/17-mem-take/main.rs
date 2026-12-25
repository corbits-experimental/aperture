mod lab;
use lab::{sink, source};

#[derive(Default)]
struct Outbox {
    draft: String,
    sent: Vec<String>,
}

impl Outbox {
    fn write(&mut self, text: &str) {
        self.draft.push_str(text);
    }

    fn send(&mut self) {
        let message = std::mem::take(&mut self.draft);
        self.sent.push(message);
    }
}

fn main() {
    let mut outbox = Outbox::default();
    outbox.write("Dear ");
    outbox.write(&source());
    outbox.send();
    sink("draft-after-send", &outbox.draft);

    outbox.write("Reminder: standup at 10");
    outbox.send();
    sink("first-sent", &outbox.sent[0]);
    sink("second-sent", &outbox.sent[1]);
}
