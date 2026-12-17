// NOTE: corpus begin good-option pattern=redundant-option-check expect=clean
pub fn has_name(name: &Option<String>) -> bool {
    name.is_some()
}
// NOTE: corpus end good-option
