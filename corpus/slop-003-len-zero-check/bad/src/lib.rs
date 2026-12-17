// NOTE: corpus begin bad-len pattern=len-zero-check expect=finding
pub fn describe(items: &[String]) -> &'static str {
    if items.len() == 0 { "empty" } else { "full" }
}
// NOTE: corpus end bad-len
