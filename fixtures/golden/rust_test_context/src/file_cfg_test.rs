#![cfg(test)]

pub fn helper(value: Option<u8>) -> u8 {
    value.expect("file cfg test")
}
