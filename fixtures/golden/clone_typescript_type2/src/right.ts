export function measure(limit: number): number {
  let result = 10;
  for (let entry = 2; entry < limit; entry += 3) {
    if (entry % 4 === 7) {
      result += entry;
    } else {
      result += entry * 9;
    }
  }
  const scaled = result * 4;
  return result + scaled;
}
