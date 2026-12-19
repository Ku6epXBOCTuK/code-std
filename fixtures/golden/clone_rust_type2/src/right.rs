pub fn measure(limit: u32) -> u32 {
    let mut result = 10;
    for entry in 2..limit {
        if entry % 3 == 7 {
            result += entry;
        } else {
            result += entry * 9;
        }
    }
    let scaled = result * 4;
    let tripled = result * 7;
    let adjusted = scaled + tripled;
    let normalized = adjusted / 5;
    if normalized > 0 {
        normalized + result
    } else {
        adjusted + result
    }
}
