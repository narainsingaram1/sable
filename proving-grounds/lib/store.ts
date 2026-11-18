import { generate } from "./seed.ts";
import type { Chaos, Store } from "./model.ts";

/** Run-scoped stores. Each benchmark run gets its own (cookie `pg_run`). */
const g = globalThis as unknown as { __pgStores?: Map<string, Store> };
const stores: Map<string, Store> = (g.__pgStores ??= new Map());
const MAX_RUNS = 500;

export function resetStore(run: string, seed: number, chaos: Chaos[], task?: string): Store {
  const s = generate(seed, run);
  s.chaos = chaos;
  s.task = task;
  stores.delete(run);
  stores.set(run, s);
  // Evict oldest runs so long benchmark sessions don't grow without bound.
  while (stores.size > MAX_RUNS) {
    const oldest = stores.keys().next().value;
    if (oldest === undefined) break;
    stores.delete(oldest);
  }
  return s;
}

export function getStore(run: string | undefined): Store {
  const key = run || "default";
  return stores.get(key) ?? resetStore(key, 1, []);
}

export function logAction(s: Store, action: string, detail: unknown) {
  s.log.push({ at: Date.now(), action, detail });
}
