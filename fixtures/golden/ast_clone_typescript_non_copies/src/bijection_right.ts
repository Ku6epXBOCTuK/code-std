function repeated(entries, other) {
  let sum = 0;
  for (const entry of entries) {
    if (entry) {
      sum += entry + other;
    }
  }
  return sum;
}
