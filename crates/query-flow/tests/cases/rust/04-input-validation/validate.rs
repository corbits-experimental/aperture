use std::fmt;

#[derive(Debug)]
pub enum ValidationError {
    Empty,
    TooLong { length: usize, limit: usize },
    Reserved(String),
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ValidationError::Empty => write!(f, "name is empty"),
            ValidationError::TooLong { length, limit } => {
                write!(f, "name has {} bytes, limit is {}", length, limit)
            }
            ValidationError::Reserved(name) => write!(f, "'{}' is reserved", name),
        }
    }
}

pub fn check_display_name(name: &str, limit: usize) -> Result<String, ValidationError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(ValidationError::Empty);
    }
    if trimmed.len() > limit {
        return Err(ValidationError::TooLong {
            length: trimmed.len(),
            limit,
        });
    }
    if trimmed.starts_with("admin:") {
        return Err(ValidationError::Reserved(trimmed.to_string()));
    }
    Ok(trimmed.to_string())
}
