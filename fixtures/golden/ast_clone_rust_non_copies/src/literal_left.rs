fn thresholded(entries: &[i64], limit: i64) -> i64 {
    let mut sum = 0;
    for entry in entries {
        if *entry > limit {
            sum += *entry * 2;
        }
    }
    sum
}
