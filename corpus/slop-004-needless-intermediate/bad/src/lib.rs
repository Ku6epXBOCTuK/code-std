// NOTE: corpus begin bad-intermediate pattern=needless-intermediate expect=finding
pub fn next_value(value: i32) -> i32 {
    let doubled = value * 2;
    doubled + 1
}
// NOTE: corpus end bad-intermediate
