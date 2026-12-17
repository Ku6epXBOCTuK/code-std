fn repeated(pair: &[i64], other: i64) -> i64 {
    let mut total = 0;
    for value in pair {
        if *value > 0 {
            total += *value + *value;
        }
    }
    total
}
