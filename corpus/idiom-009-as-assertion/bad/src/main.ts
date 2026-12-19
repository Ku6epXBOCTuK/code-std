// NOTE: corpus begin bad-as pattern=as expect=finding
export function label(value: unknown): string {
  return `${value as string}`;
}
// NOTE: corpus end bad-as
