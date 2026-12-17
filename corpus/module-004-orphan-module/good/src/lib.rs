// NOTE: corpus begin good-orphan pattern=orphan-module expect=clean
mod worker {
    pub fn run() -> &'static str {
        "ready"
    }
}

pub fn status() -> &'static str {
    worker::run()
}
// NOTE: corpus end good-orphan
