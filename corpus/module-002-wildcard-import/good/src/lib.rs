// NOTE: corpus begin good-import pattern=wildcard-import expect=clean
mod model {
    pub struct Session {
        pub id: u32,
    }
}

use model::Session;

pub fn session_id(session: &Session) -> u32 {
    session.id
}
// NOTE: corpus end good-import
