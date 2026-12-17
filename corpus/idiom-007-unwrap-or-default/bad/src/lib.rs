// NOTE: corpus begin bad-default pattern=unwrap-or-default expect=finding
pub fn retry_limit(override_limit: Option<u32>) -> u32 {
    match override_limit {
        Some(limit) => limit,
        None => 0,
    }
}
// NOTE: corpus end bad-default
