mod lab;
use lab::{sink, source};
mod request;

use request::RequestBuilder;

fn main() {
    let key = source();
    let request = RequestBuilder::new("/v1/reports")
        .header("X-Api-Key", &key)
        .header("Accept", "application/json")
        .query("page", "2")
        .build();

    sink("url", &request.url);
    sink("headers", &request.headers);

    let retry = RequestBuilder::new("/v1/health").query("key", "none").query("key", &key).build();
    sink("retry-url", retry.url);
}
