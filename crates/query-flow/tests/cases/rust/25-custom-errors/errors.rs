use std::fmt;

#[derive(Debug)]
pub enum AppError {
    NotFound(String),
    Denied { attempts: u32 },
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AppError::NotFound(what) => write!(f, "not found: {}", what),
            AppError::Denied { attempts } => write!(f, "denied after {} attempt(s)", attempts),
        }
    }
}

impl std::error::Error for AppError {}
