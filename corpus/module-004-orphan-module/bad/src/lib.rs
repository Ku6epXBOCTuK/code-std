// NOTE: corpus begin bad-orphan pattern=orphan-module expect=finding
mod orphan {
    pub fn never_called() -> &'static str {
        "unused"
    }
}

pub fn status() -> &'static str {
    "ready"
}
// NOTE: corpus end bad-orphan
