// NOTE: corpus begin good-default pattern=unwrap-or-default expect=clean
pub fn retry_limit(override_limit: Option<u32>) -> u32 {
    override_limit.unwrap_or_default()
}
// NOTE: corpus end good-default
