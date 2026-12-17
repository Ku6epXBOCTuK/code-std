// NOTE: corpus begin good-len pattern=len-zero-check expect=clean
pub fn describe(items: &[String]) -> &'static str {
    if items.is_empty() { "empty" } else { "full" }
}
// NOTE: corpus end good-len
