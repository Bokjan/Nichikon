import { type Build, run } from './worker';

/** Put in by `build/worker.ts`. */
declare const __BUILD__: Build;

run(self as unknown as ServiceWorkerGlobalScope, __BUILD__);
