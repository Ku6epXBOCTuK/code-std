// NOTE: corpus begin bad-iterator pattern=iterator-chain expect=finding
pub fn sum_even(values: &[i32]) -> i32 {
    let mut total = 0;
    for value in values {
        if value % 2 == 0 {
            total += value;
        }
    }
    total
}
// NOTE: corpus end bad-iterator
