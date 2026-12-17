// NOTE: corpus begin bad-noop pattern=noop-binding expect=finding
pub fn increment(value: i32) -> i32 {
    let value = value;
    value + 1
}
// NOTE: corpus end bad-noop
