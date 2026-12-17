fn adjusted(entries: &[i64], offset: i64) -> i64 {
    let mut sum = 0;
    for entry in entries {
        if *entry > offset {
            sum += *entry - 4;
        }
    }
    sum
}
