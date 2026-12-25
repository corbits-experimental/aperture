mod lab;
use lab::{sink, source};

use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct AuditLog {
    lines: Vec<String>,
}

struct Service {
    log: Rc<RefCell<AuditLog>>,
}

impl Service {
    fn record(&self, entry: String) {
        self.log.borrow_mut().lines.push(entry);
    }
}

fn main() {
    let shared = Rc::new(RefCell::new(AuditLog::default()));
    let private = Rc::new(RefCell::new(AuditLog::default()));

    let billing = Service { log: Rc::clone(&shared) };
    let health = Service { log: Rc::clone(&private) };

    let early = shared.borrow().lines.clone();
    billing.record(format!("charge for {}", source()));
    health.record("ping ok".to_string());

    sink("shared-log", &shared.borrow().lines);
    sink("health-log", &private.borrow().lines);
    sink("early-copy", early);
}
