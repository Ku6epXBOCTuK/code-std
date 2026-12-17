// NOTE: corpus begin good-arms pattern=duplicated-arms expect=clean
pub fn is_retryable(kind: &str) -> bool {
    match kind {
        "timeout" | "unavailable" => true,
        _ => false,
    }
}
// NOTE: corpus end good-arms
