// NOTE: corpus begin bad-error pattern=error-conversion expect=finding
pub fn parse_port(text: &str) -> Result<u16, String> {
    match text.parse::<u16>() {
        Ok(port) => Ok(port),
        Err(_) => Err("invalid port".to_owned()),
    }
}
// NOTE: corpus end bad-error
