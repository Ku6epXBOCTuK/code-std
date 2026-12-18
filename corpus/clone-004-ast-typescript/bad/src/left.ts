// NOTE: corpus begin ast-pair side=left pattern=ast-clone expect=finding
function accumulate(values) {
  let total = 0;
  for (const value of values) {
    if (value > 0) {
      total += value;
    }
  }
  return total;
}
// NOTE: corpus end ast-pair
