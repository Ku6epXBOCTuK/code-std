// NOTE: corpus begin good-mixed pattern=mixed-responsibility expect=clean
mod storage {
    pub fn load() -> Vec<String> {
        vec!["alpha".to_owned()]
    }
}

mod report {
    pub fn count(items: &[String]) -> String {
        format!("{} items", items.len())
    }
}

pub fn summary() -> String {
    report::count(&storage::load())
}
// NOTE: corpus end good-mixed
