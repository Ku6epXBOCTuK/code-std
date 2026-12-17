export function Chip({ value }: { value: unknown }) {
  return <span>{value as string}</span>;
}
