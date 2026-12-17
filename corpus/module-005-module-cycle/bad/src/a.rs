// NOTE: corpus begin bad-cycle-a pattern=module-cycle expect=finding
pub fn a_value() -> u32 {
    crate::b::b_value() + 1
}
// NOTE: corpus end bad-cycle-a
