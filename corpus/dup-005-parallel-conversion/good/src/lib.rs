// NOTE: corpus begin good-conversion pattern=parallel-conversion expect=clean
fn parse_number<T: std::str::FromStr>(text: &str) -> Result<T, &'static str> {
    text.parse::<T>().map_err(|_| "invalid number")
}

pub fn parse_width(text: &str) -> Result<u32, &'static str> {
    parse_number(text)
}

pub fn parse_height(text: &str) -> Result<u32, &'static str> {
    parse_number(text)
}
// NOTE: corpus end good-conversion
