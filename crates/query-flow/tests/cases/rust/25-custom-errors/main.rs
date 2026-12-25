mod lab;
use lab::{sink, source};
mod errors;

use errors::AppError;

fn load_user(id: &str) -> Result<u32, AppError> {
    id.parse::<u32>().map_err(|_| AppError::NotFound(id.to_string()))
}

fn authorise(password: &str) -> Result<(), AppError> {
    if password.len() < 64 {
        return Err(AppError::Denied { attempts: 1 });
    }
    Ok(())
}

fn main() {
    let input = source();
    if let Err(e) = load_user(&input) {
        sink("lookup-error", e.to_string());
    }
    let denied = authorise(&input);
    sink("auth-error", &denied);

    let wrapped: Result<u32, String> = load_user(&input).map_err(|e| format!("request failed: {}", e));
    sink("wrapped-error", wrapped);
    sink("default-user", load_user(&input).unwrap_or(0));
}
