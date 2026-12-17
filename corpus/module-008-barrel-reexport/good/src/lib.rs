// NOTE: corpus begin good-reexport pattern=barrel-reexport expect=clean
mod internal {
    pub struct Token(pub u32);
}

pub use internal::Token;

pub fn token_id(token: &Token) -> u32 {
    token.0
}
// NOTE: corpus end good-reexport
