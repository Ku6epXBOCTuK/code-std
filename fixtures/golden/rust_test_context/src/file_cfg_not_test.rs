#![cfg(not(test))]

pub fn helper(value: Option<u8>) -> u8 {
    value.unwrap()
}
