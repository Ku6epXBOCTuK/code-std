// NOTE: corpus begin bad-cycle-a pattern=module-cycle expect=finding
import { b } from "./b";

export function a(): number {
    return b() + 1;
}
// NOTE: corpus end bad-cycle-a
