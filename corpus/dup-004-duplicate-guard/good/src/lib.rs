// NOTE: corpus begin good-guard pattern=duplicate-guard expect=clean
pub fn first_two(values: &[i32]) -> Option<(i32, i32)> {
    if values.len() < 2 {
        return None;
    }
    Some((values[0], values[1]))
}
// NOTE: corpus end good-guard
