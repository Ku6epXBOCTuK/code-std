function scaled(entries, limit) {
  let sum = 0;
  for (const entry of entries) {
    if (entry) {
      sum += entry * 3;
    }
  }
  return sum;
}
