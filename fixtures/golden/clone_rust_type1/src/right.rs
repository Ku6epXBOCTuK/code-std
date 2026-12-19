// NOTE: The same unit with comments and different whitespace.
pub fn classify(value: u32) -> u32 {
	let mut total = 0;

	for item in 1..value {
		if item % 2 == 0 {
			// NOTE: Add the item once.
			total += item;
		} else {
			total += item * 2; // NOTE: Double it.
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
