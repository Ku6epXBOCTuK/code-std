export function formatCount(value: number): string {
  return `${Math.trunc(value)} items`;
}

export function parseCount(input: string): number | undefined {
  const parsed = Number(input);
  return Number.isFinite(parsed) ? parsed : undefined;
}
