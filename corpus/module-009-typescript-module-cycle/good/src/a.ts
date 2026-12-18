// NOTE: corpus begin good-cycle-a pattern=module-cycle expect=clean
import { b } from "./b";

export function a(): number {
    return b();
}
// NOTE: corpus end good-cycle-a
