// NOTE: corpus begin ast-pair side=right
function collect(entries) {
  let sum = 0;
  for (const entry of entries) {
    if (entry > 0) {
      sum += entry;
    }
  }
  return sum;
}
// NOTE: corpus end ast-pair
