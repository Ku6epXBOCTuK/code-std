// NOTE: corpus begin bad-reexport pattern=barrel-reexport expect=finding
mod internal {
    pub fn normalize(value: u32) -> u32 {
        value.max(1)
    }

    pub struct Token(pub u32);
}

pub use internal::{normalize, Token};

pub fn token_id(token: &Token) -> u32 {
    normalize(token.0)
}
// NOTE: corpus end bad-reexport
