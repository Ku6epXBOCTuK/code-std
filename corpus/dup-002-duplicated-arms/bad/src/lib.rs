// NOTE: corpus begin bad-arms pattern=duplicated-arms expect=finding
pub fn is_retryable(kind: &str) -> bool {
    match kind {
        "timeout" => true,
        "unavailable" => true,
        _ => false,
    }
}
// NOTE: corpus end bad-arms
