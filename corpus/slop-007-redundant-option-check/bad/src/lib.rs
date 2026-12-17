// NOTE: corpus begin bad-option pattern=redundant-option-check expect=finding
pub fn has_name(name: &Option<String>) -> bool {
    if name.is_some() { true } else { false }
}
// NOTE: corpus end bad-option
