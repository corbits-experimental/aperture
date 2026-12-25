pub struct Session {
    owner: String,
    token: String,
}

impl Session {
    pub fn new(owner: &str, token: &str) -> Self {
        Session {
            owner: owner.to_string(),
            token: token.to_string(),
        }
    }

    pub fn header(&self) -> String {
        format!("Authorization: Bearer {} ({})", self.token, self.owner.len())
    }

    pub fn rotate(&mut self, next: &str) -> String {
        std::mem::replace(&mut self.token, next.to_string())
    }
}
