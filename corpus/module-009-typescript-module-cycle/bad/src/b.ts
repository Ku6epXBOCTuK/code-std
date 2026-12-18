// NOTE: corpus begin bad-cycle-b pattern=module-cycle expect=finding
import { a } from "./a";

export function b(): number {
    return a() + 1;
}
// NOTE: corpus end bad-cycle-b
