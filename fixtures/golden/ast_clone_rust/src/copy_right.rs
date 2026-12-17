fn collect(entries: &[i64]) -> i64 {
    let mut sum = 0;
    for entry in entries {
        if *entry > 0 {
            sum += *entry;
        }
    }
    sum
}

struct Marker;
