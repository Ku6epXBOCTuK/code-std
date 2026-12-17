// NOTE: corpus begin bad-port pattern=duplicated-error-map expect=finding
pub fn connect(host: &str, port: &str) -> Result<String, &'static str> {
    let port = port.parse::<u16>().map_err(|_| "invalid port")?;
    Ok(format!("{host}:{port}"))
}

pub fn listen(port: &str) -> Result<u16, &'static str> {
    port.parse::<u16>().map_err(|_| "invalid port")
}
// NOTE: corpus end bad-port
