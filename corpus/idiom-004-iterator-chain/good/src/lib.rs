// NOTE: corpus begin good-iterator pattern=iterator-chain expect=clean
pub fn sum_even(values: &[i32]) -> i32 {
    values.iter().copied().filter(|value| value % 2 == 0).sum()
}
// NOTE: corpus end good-iterator
