/**
 * Minimal save gate for character lifecycle invokes.
 *
 * Debounced view-pref saves and direct `save_settings` calls are full-object
 * writes. If one is dispatched before a backend lifecycle invoke and lands
 * after it, it overwrites the backend's committed identity (or legacy-key
 * purge) with stale state. The gate flushes pending saves, suspends new ones,
 * lets the backend commit, reloads settings from the backend, then resumes.
 *
 * It deliberately carries no recipe-data reapply/evict logic — the DB owns the
 * per-character hidden ids, so there is nothing to merge back.
 */

type FlushFn = () => Promise<void>;

const flushers = new Set<FlushFn>();
let suspended = false;

export function registerSettingsSaveFlusher(flush: FlushFn): () => void {
  flushers.add(flush);
  return () => flushers.delete(flush);
}

export function isSettingsSaveSuspended(): boolean {
  return suspended;
}

export function suspendSettingsSaves(): void {
  suspended = true;
}

export function resumeSettingsSaves(): void {
  suspended = false;
}

export async function flushSettingsSaves(): Promise<void> {
  for (const flush of flushers) await flush();
}
