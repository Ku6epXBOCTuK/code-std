// NOTE: corpus begin good-port pattern=duplicated-error-map expect=clean
fn parse_port(text: &str) -> Result<u16, &'static str> {
    text.parse::<u16>().map_err(|_| "invalid port")
}

pub fn connect(host: &str, port: &str) -> Result<String, &'static str> {
    let port = parse_port(port)?;
    Ok(format!("{host}:{port}"))
}

pub fn listen(port: &str) -> Result<u16, &'static str> {
    parse_port(port)
}
// NOTE: corpus end good-port
