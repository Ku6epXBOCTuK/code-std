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
    result + scaled
}
