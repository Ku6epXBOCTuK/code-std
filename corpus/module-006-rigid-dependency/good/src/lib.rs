// NOTE: corpus begin good-rigid pattern=rigid-dependency expect=clean
mod store {
    pub trait Repository {
        fn load(&self) -> u32;
    }
}

mod service {
    pub fn load(repository: &impl crate::store::Repository) -> u32 {
        repository.load()
    }
}
// NOTE: corpus end good-rigid
