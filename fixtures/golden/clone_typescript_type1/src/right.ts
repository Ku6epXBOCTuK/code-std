// NOTE: The same logic with comments and different whitespace.
export function classify(value: number): number {
	let total = 0;

	for (let item = 1; item < value; item += 1) {
		if (item % 2 === 0) {
			// NOTE: Add the item once.
			total += item;
		} else {
			total += item * 2; // NOTE: Double it.
		}
	}

	const doubled = total * 2;
	return total + doubled;
}
