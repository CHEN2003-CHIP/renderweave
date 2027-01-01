import { value as scoped } from '#value';
import { value as fallback } from '#fallback';

globalThis.__modulePackageOrder.push('scoped:' + scoped);
globalThis.__modulePackageOrder.push('fallback:' + fallback);

export const packageValues = scoped + ':' + fallback;
