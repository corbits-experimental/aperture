mod lab;
use lab::{sink, source};

struct EventBus {
    handlers: Vec<Box<dyn Fn(&str) -> String>>,
}

impl EventBus {
    fn subscribe(&mut self, handler: impl Fn(&str) -> String + 'static) {
        self.handlers.push(Box::new(handler));
    }

    fn publish(&self, event: &str) -> Vec<String> {
        self.handlers.iter().map(|h| h(event)).collect()
    }
}

fn main() {
    let tenant = source();
    let mut bus = EventBus { handlers: Vec::new() };

    let prefix = tenant.clone();
    bus.subscribe(move |event| format!("{}/{}", prefix, event));
    bus.subscribe(|event| format!("metrics/{}", event));
    let width = tenant.len();
    bus.subscribe(move |event| format!("{}:{}", width, event));

    let results = bus.publish("login");
    sink("tenant-route", &results[0]);
    sink("sized-route", &results[2]);
}
