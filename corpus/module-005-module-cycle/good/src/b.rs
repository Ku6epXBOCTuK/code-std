// NOTE: corpus begin good-cycle-b pattern=module-cycle expect=clean
pub fn b_value() -> u32 {
    crate::a::a_value() + 1
}
// NOTE: corpus end good-cycle-b
