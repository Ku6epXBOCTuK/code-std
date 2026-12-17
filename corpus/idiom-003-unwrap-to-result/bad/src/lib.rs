// NOTE: corpus begin bad-unwrap pattern=unwrap expect=finding
pub fn parse_count(input: Option<&str>) -> Result<usize, &'static str> {
    let text = input.unwrap();
    text.parse::<usize>().map_err(|_| "bad count")
}
// NOTE: corpus end bad-unwrap
