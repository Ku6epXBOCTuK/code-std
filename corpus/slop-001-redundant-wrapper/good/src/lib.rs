// NOTE: corpus begin good-wrapper pattern=redundant-wrapper expect=clean
pub struct User {
    pub name: String,
}

pub fn greet(user: &User) -> String {
    format!("hello {}", user.name)
}
// NOTE: corpus end good-wrapper
