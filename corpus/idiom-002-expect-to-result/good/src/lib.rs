// NOTE: corpus begin good-expect pattern=expect expect=clean
pub fn parse_port(input: Option<&str>) -> Result<u16, &'static str> {
    let text = input.ok_or("missing port")?;
    text.parse::<u16>().map_err(|_| "bad port")
}

#[test]
fn parses_some_port() {
    let value: Option<&str> = Some("80");
    assert_eq!(value.expect("port is present"), "80");
}
// NOTE: corpus end good-expect
