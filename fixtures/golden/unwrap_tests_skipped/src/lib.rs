pub fn value_or_default(input: Option<i32>) -> i32 {
    input.unwrap_or_default()
}

#[test]
fn root_test() {
    let value: Option<i32> = None;
    let _ = value.expect("value is present");
}

#[cfg(test)]
mod tests {
    #[test]
    fn uses_unwrap() {
        let value: Option<i32> = None;
        let _ = value.unwrap();
    }

    #[test]
    fn uses_expect() {
        let value: Option<i32> = None;
        let _ = value.expect("value is present");
    }
}
