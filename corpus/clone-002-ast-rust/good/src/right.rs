// NOTE: corpus begin ast-clean side=right
pub fn scrub(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_whitespace()).collect()
}
// NOTE: corpus end ast-clean
