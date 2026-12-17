// NOTE: corpus begin good-unwrap pattern=unwrap expect=clean
pub fn parse_count(input: Option<&str>) -> Result<usize, &'static str> {
    let text = input.ok_or("missing count")?;
    text.parse::<usize>().map_err(|_| "bad count")
}

#[test]
fn parses_some_count() {
    let value: Option<&str> = Some("3");
    assert_eq!(value.unwrap(), "3");
}
// NOTE: corpus end good-unwrap
