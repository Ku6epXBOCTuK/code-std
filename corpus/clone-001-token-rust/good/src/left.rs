// NOTE: corpus begin token-clean side=left pattern=token-clone expect=clean
pub fn total(values: &[i32]) -> i32 {
    let mut total = 0;
    for value in values {
        total += *value;
    }
    total
}
// NOTE: corpus end token-clean
