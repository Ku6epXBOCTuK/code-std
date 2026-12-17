// NOTE: corpus begin bad-guard pattern=duplicate-guard expect=finding
pub fn first_two(values: &[i32]) -> Result<(i32, i32), &'static str> {
    if values.len() < 2 {
        return Err("need two values");
    }
    let first = values[0];
    if values.len() < 2 {
        return Err("need two values");
    }
    let second = values[1];
    Ok((first, second))
}
// NOTE: corpus end bad-guard
