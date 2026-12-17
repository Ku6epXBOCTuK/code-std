type Payload = { id: number };

const raw: unknown = { id: 7 };
export const payload = raw as Payload;
const text: unknown = "ready";
export const label = text as string;
