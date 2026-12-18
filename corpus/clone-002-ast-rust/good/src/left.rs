// NOTE: corpus begin ast-clean side=left pattern=ast-clone expect=clean
pub fn total(values: &[i32]) -> i32 {
    let mut total = 0;
    for value in values {
        total += *value;
    }
    total
}
// NOTE: corpus end ast-clean
