// NOTE: corpus begin ast-clean side=left pattern=ast-clone expect=clean
export function total(values: number[]): number {
  let sum = 0;
  for (const value of values) {
    sum += value;
  }
  return sum;
}
// NOTE: corpus end ast-clean
