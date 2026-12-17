// NOTE: corpus begin bad-boolean pattern=redundant-boolean-branch expect=finding
pub fn is_positive(value: i32) -> bool {
    if value > 0 { true } else { false }
}
// NOTE: corpus end bad-boolean
