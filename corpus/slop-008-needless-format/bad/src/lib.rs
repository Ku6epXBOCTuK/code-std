// NOTE: corpus begin bad-format-slop pattern=needless-format expect=finding
pub fn label(name: &str) -> String {
    format!("{name}")
}
// NOTE: corpus end bad-format-slop
