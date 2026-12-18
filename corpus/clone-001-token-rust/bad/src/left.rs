// NOTE: corpus begin token-pair side=left pattern=token-clone expect=finding
pub fn classify(value: u32) -> u32 {
    let mut total = 0;
    for item in 1..value {
        if item % 2 == 0 {
            total += item;
        } else {
            total += item * 2;
        }
    }
    let doubled = total * 2;
    total + doubled
}
// NOTE: corpus end token-pair
