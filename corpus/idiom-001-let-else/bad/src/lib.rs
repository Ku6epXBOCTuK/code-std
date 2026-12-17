// NOTE: corpus begin bad-let-else pattern=let-else expect=finding
pub fn read_port(input: Option<&str>) -> Result<u16, &'static str> {
    match input {
        Some(text) => text.parse::<u16>().map_err(|_| "bad port"),
        None => Err("missing port"),
    }
}
// NOTE: corpus end bad-let-else
