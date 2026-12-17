// NOTE: corpus begin bad-wrapper pattern=redundant-wrapper expect=finding
pub struct User {
    pub name: String,
}

impl User {
    pub fn name(&self) -> &str {
        &self.name
    }
}

pub fn greet(user: &User) -> String {
    format!("hello {}", user.name())
}
// NOTE: corpus end bad-wrapper
