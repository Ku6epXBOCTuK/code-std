fn main() {
    let value: Result<i32, &str> = Ok(1);
    let present = value.unwrap();
    let missing: Option<i32> = None;
    let fallback = missing.expect("value is present");
    println!("{present} {fallback}");
}
