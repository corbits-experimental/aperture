mod lab;
use lab::{sink, source};
mod config;

use config::Config;

fn main() {
    let secret = source();
    let raw = format!(
        "# service settings\nhost = db.internal\nport = 5432\ntoken = {}\n",
        secret
    );
    let config = Config::parse(&raw);
    sink("db-host", config.get("host"));
    sink("db-token", config.get("token"));
    sink("summary", config.summary());
}
