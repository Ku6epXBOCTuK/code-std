// NOTE: corpus begin token-clean side=right
pub fn scrub(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_whitespace()).collect()
}
// NOTE: corpus end token-clean
