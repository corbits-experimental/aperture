pub struct StoredUser {
    pub id: u64,
    pub display: String,
    pub recovery_phrase: String,
}

#[derive(Debug)]
pub struct PublicUser {
    pub id: u64,
    pub display: String,
}

impl From<StoredUser> for PublicUser {
    fn from(user: StoredUser) -> Self {
        PublicUser {
            id: user.id,
            display: user.display,
        }
    }
}

impl From<PublicUser> for String {
    fn from(user: PublicUser) -> Self {
        format!("#{} {}", user.id, user.display)
    }
}
