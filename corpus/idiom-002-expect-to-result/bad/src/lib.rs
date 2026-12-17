// NOTE: corpus begin bad-expect pattern=expect expect=finding
pub fn parse_port(input: Option<&str>) -> Result<u16, &'static str> {
    let text = input.expect("missing port");
    text.parse::<u16>().map_err(|_| "bad port")
}
// NOTE: corpus end bad-expect
