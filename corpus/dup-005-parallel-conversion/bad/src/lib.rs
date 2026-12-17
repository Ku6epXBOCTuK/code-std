// NOTE: corpus begin bad-conversion pattern=parallel-conversion expect=finding
pub fn parse_width(text: &str) -> Result<u32, &'static str> {
    text.parse::<u32>().map_err(|_| "invalid number")
}

pub fn parse_height(text: &str) -> Result<u32, &'static str> {
    text.parse::<u32>().map_err(|_| "invalid number")
}
// NOTE: corpus end bad-conversion
