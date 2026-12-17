// NOTE: corpus begin bad-rigid pattern=rigid-dependency expect=finding
mod store {
    pub struct Store {
        pub value: u32,
    }
}

mod service {
    pub fn load(store: &crate::store::Store) -> u32 {
        store.value
    }
}
// NOTE: corpus end bad-rigid
