// NOTE: corpus begin token-clean side=right
export function scrub(text: string): string {
  return text.replace(/\s+/g, "");
}
// NOTE: corpus end token-clean
