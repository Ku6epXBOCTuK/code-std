// NOTE: corpus begin struct-shape side=right
pub struct RightRecord {
    pub id: u64,
    pub name: String,
    pub active: bool,
    pub score: i32,
}
// NOTE: corpus end struct-shape
// NOTE: corpus begin tiny-units side=right
fn sample() {
    let a0 = 0;
    let a1 = 1;
    let a2 = 2;
    let a3 = 3;
    let a4 = 4;
    let a5 = 5;
    let a6 = 6;
    let a7 = 7;
}
// NOTE: corpus end tiny-units
// NOTE: corpus begin error-map side=right
pub fn parse_right(text: &str) -> Result<u32, String> {
    text.parse().map_err(|error| format!("parse failed: {error}"))
}
// NOTE: corpus end error-map
