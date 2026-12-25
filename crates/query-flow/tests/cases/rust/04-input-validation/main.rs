mod lab;
use lab::{sink, source};
mod validate;

use validate::check_display_name;

fn main() {
    let name = source();
    let accepted = match check_display_name(&name, 64) {
        Ok(clean) => clean,
        Err(err) => err.to_string(),
    };
    sink("accepted-name", accepted);

    let strict = check_display_name(&name, 3).map_err(|_| "name rejected");
    sink("strict-result", strict);

    if let Err(err) = check_display_name(&format!("admin:{}", name), 200) {
        sink("reserved-error", err.to_string());
    }
}
