export function classify(value: number): number {
  let total = 0;
  total += 1;
  for (let item = 1; item < value; item += 1) {
    if (item % 2 === 0) {
      total += item;
    } else {
      total += item * 2;
    }
  }
  const doubled = total * 2;
  return total + doubled;
}
