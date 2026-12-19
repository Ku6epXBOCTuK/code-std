// NOTE: corpus begin type-shape side=left pattern=token-clone expect=clean
export interface LeftRecord {
  id: number;
  name: string;
  active: boolean;
  score: number;
}
// NOTE: corpus end type-shape
// NOTE: corpus begin tiny-units side=left pattern=token-clone expect=clean
function sample() {
  let a0 = 0;
  let a1 = 1;
  let a2 = 2;
  let a3 = 3;
  let a4 = 4;
  let a5 = 5;
  let a6 = 6;
  let a7 = 7;
}
// NOTE: corpus end tiny-units
// NOTE: corpus begin conversion side=left pattern=token-clone expect=clean
export function parseLeft(text: string): number {
  return Number.parseInt(text, 10);
}
// NOTE: corpus end conversion
