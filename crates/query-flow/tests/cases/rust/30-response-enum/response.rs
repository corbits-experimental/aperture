#[derive(Debug)]
pub enum Response {
    Ok(String),
    Failed { code: u16, detail: String },
}

impl Response {
    pub fn body(&self) -> String {
        match self {
            Response::Ok(text) => text.clone(),
            Response::Failed { code, .. } => format!("upstream error {}", code),
        }
    }
}
