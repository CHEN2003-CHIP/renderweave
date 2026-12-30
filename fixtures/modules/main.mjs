import { add } from './math.mjs';
import doubled from './dep.mjs';
__moduleOrder.push('main');
globalThis.__moduleResult = add(doubled, 2);
export const answer = 42;
export default __moduleResult;
