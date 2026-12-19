use super::root;
use crate::a::a_value;

pub fn b_value(value: u32) -> u32 {
    let doubled = value.saturating_mul(2);
    root().wrapping_add(a_value(doubled))
}
