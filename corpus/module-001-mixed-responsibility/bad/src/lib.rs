// NOTE: corpus begin bad-mixed pattern=mixed-responsibility expect=finding
mod storage {
    pub fn load() -> Vec<String> {
        vec!["alpha".to_owned()]
    }

    pub fn summary() -> String {
        let items = load();
        format!("{} items", items.len())
    }
}

pub fn summary() -> String {
    storage::summary()
}
// NOTE: corpus end bad-mixed
