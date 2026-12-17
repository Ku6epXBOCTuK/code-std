// NOTE: corpus begin good-error pattern=error-conversion expect=clean
#[derive(Debug)]
pub struct PortError;

impl From<std::num::ParseIntError> for PortError {
    fn from(_: std::num::ParseIntError) -> Self {
        Self
    }
}

pub fn parse_port(text: &str) -> Result<u16, PortError> {
    Ok(text.parse::<u16>()?)
}
// NOTE: corpus end good-error
