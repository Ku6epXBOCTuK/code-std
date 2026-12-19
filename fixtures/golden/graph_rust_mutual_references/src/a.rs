use super::root;
use crate::b::b_value;

pub fn a_value(value: u32) -> u32 {
    if value == 0 {
        return root();
    }
    let previous = value - 1;
    b_value(previous) + value
}
