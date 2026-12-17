// NOTE: corpus begin good-let-else pattern=let-else expect=clean
pub fn read_port(input: Option<&str>) -> Result<u16, &'static str> {
    let Some(text) = input else {
        return Err("missing port");
    };
    text.parse::<u16>().map_err(|_| "bad port")
}
// NOTE: corpus end good-let-else
