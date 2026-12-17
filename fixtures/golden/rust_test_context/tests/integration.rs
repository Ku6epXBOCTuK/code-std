mod helpers;

include!("included.rs");

#[path = "../src/shared.rs"]
mod shared;

pub fn run(value: Option<u8>) -> u8 {
    let _ = helpers::helper(value);
    value.expect("integration")
}
