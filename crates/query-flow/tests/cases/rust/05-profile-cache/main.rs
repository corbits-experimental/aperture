mod lab;
use lab::{sink, source};
mod cache;

use cache::Cache;

fn main() {
    let mut cache = Cache::new();
    let nickname = source();
    cache.put("user:1", nickname);
    cache.put("user:2", "guest".to_string());

    sink("first-user", cache.get("user:1"));
    sink("second-user", cache.get("user:2"));

    let before = cache.get("user:1").cloned();
    cache.put("user:1", "[deleted]".to_string());
    sink("after-delete", cache.get("user:1"));
    sink("snapshot", before);
}
