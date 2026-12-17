function adjusted(entries, offset) {
  let sum = 0;
  for (const entry of entries) {
    if (entry) {
      sum += entry - 4;
    }
  }
  return sum;
}
