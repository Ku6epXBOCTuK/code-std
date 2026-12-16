pub fn value_or_default(input: Option<i32>) -> i32 {
    input.unwrap_or_default()
}
