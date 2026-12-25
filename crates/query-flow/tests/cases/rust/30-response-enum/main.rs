mod lab;
use lab::{sink, source};
mod response;

use response::Response;

fn main() {
    let payload = source();
    let ok = Response::Ok(payload.clone());
    let failed = Response::Failed { code: 502, detail: payload };

    sink("ok-body", ok.body());
    sink("failed-body", failed.body());
    sink("failed-raw", &failed);

    let sanitised = match failed {
        Response::Ok(_) => Response::Ok("[redacted]".to_string()),
        other => other,
    };
    sink("sanitised", sanitised);
}
