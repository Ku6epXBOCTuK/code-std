// NOTE: corpus begin token-pair side=left pattern=token-clone expect=finding
export function classify(value: number): number {
  let total = 0;
  for (let item = 1; item < value; item += 1) {
    if (item % 2 === 0) {
      total += item;
    } else {
      total += item * 2;
    }
  }
  const doubled = total * 2;
  const tripled = total * 3;
  const adjusted = doubled + tripled;
  return adjusted + total;
}
// NOTE: corpus end token-pair
