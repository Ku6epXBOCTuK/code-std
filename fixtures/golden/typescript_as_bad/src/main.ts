export type User = { name: string };

export function userFrom(raw: unknown): User {
  const user = raw as User;
  return user;
}

export function label(id: number | string): string {
  return `${id as string}`;
}
