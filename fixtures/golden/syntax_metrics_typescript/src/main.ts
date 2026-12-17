// @ts-ignore
const top = (input as any)!;

// @ts-ignore because the payload is validated at runtime
export function pick(flag: boolean, count: number): number {
  let total = 0;
  if (flag) {
    if (count > 0) {
      if (flag) {
        if (count > 1) {
          total += 1;
        } else {
          total -= 1;
        }
      }
    } else {
      total += 2;
    }
  } else {
    total -= 2;
  }
  for (let index = 0; index < count; index += 1) {
    if (flag && index > 0) {
      total += index;
    } else {
      total -= index;
    }
  }
  return total;
}

// @ts-expect-error -- mismatch is intentional
export const bad: number = "x";

// @ts-expect-error
export const other: number = "y";

export const convert = (value: unknown): string => value as string;

export function branch(input: string | null): string {
  return input ?? "missing";
}
