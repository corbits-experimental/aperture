#![allow(dead_code)]
pub fn source() -> String { "T41NT".to_string() }
pub fn sink<T: std::fmt::Debug>(id: &str, value: T) {
    let yes = format!("{:?}", value).to_lowercase().contains("t41nt");
    println!("{} {}", if yes { "YES" } else { "NO" }, id);
}
