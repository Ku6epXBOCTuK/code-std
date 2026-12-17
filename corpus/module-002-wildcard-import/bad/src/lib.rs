// NOTE: corpus begin bad-import pattern=wildcard-import expect=finding
mod model {
    pub struct Session {
        pub id: u32,
    }
}

use model::*;

pub fn session_id(session: &Session) -> u32 {
    session.id
}
// NOTE: corpus end bad-import
