mod lab;
use lab::{sink, source};

fn normalise(input: &str) -> String {
    input.trim().to_ascii_lowercase()
}

fn main() {
    let query = source();
    let query = normalise(&query);
    sink("search-term", &query);

    {
        let query = normalise("  Recent Orders ");
        sink("default-search", &query);
    }
    sink("outer-search", format!("q={}", query));

    let query = query.split_whitespace().count();
    sink("word-count", query);
}
