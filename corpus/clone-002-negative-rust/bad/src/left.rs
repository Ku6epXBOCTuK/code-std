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
    let tripled = total * 3;
    let adjusted = doubled + tripled;
    let normalized = adjusted / 2;
    if normalized > 0 {
        normalized + total
    } else {
        adjusted + total
    }
}
// NOTE: corpus end token-pair
#[cfg(test)]
mod tests {
    // NOTE: corpus begin test-duplicate side=left pattern=token-clone expect=clean
    #[test]
    fn parses_left() {
        let mut total = 0;
        for item in 1..100 {
            if item % 2 == 0 {
                total += item;
            } else {
                total += item * 2;
            }
        }
        let doubled = total * 2;
        let tripled = total * 3;
        let adjusted = doubled + tripled;
        let normalized = adjusted / 2;
        if normalized > 0 {
            assert_eq!(normalized + total, normalized + total);
        } else {
            assert_eq!(adjusted + total, adjusted + total);
        }
    }
    // NOTE: corpus end test-duplicate
}
