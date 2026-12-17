// NOTE: corpus begin bad-cycle-b pattern=module-cycle expect=finding
pub fn b_value() -> u32 {
    crate::a::a_value() + 1
}
// NOTE: corpus end bad-cycle-b
