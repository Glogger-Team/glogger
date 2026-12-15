import { ref, type Ref } from "vue";
import {
  useSettingsStore,
  flushSettingsSaves,
  hasSettingsSaveBlock,
  hasBlockedDeferredWrite,
  getPersistedViewPreferences,
} from "../stores/settingsStore";

type SharedPrefsEntry = {
  screenKey: string;
  prefs: Ref<any>;
  update: (partial: any) => void;
  cancelPendingSave: () => void;
  flushPendingSave: () => Promise<void>;
  resumeDeferredSave: () => void;
  dropDeferredSave: () => void;
  peekDeferred: () => any | null;
  consumeDeferred: () => void;
  consumeDeferredIfUnchanged: (seq: number) => void;
  deferredSeqNow: () => number;
  suppress: () => void;
  unsuppress: () => void;
};

/** Shared ref cache so multiple components using the same screenKey share reactive state. */
const _sharedRefs = new Map<string, SharedPrefsEntry>();

// Character lifecycle ops rewrite settings on the backend. Suspension is
// refcounted so overlapping ops cannot resume each other early, and in-flight
// writes are tracked so prepare() can wait for a timer that already fired.
let suspensionCount = 0;
const _inFlight = new Set<Promise<boolean>>();
// Per-entry state at prepare time, used to reapply only the user's delta.
const _baselines = new Map<string, any>();
// Latch failures from settled writes too: a save can fail and leave the set
// before a later drain observes it. prepare() must abort on any failed write.
let writeFailure: string | null = null;
let writeFailureSeq = 0;
let deferredSeq = 0;

export function clearPrefsWriteFailure(): void {
  writeFailureSeq++;
  writeFailure = null;
}

/**
 * Drop a cached ref so the next useViewPrefs call re-reads persisted settings.
 * Cancels any debounced save first — a pending write would otherwise resurrect
 * the very key a rename/delete just removed on disk.
 */
export function evictViewPrefs(screenKey: string): void {
  const entry = _sharedRefs.get(screenKey);
  if (!entry) return;
  entry.cancelPendingSave();
  _sharedRefs.delete(screenKey);
}

/** Cancel only the queued write for one key — unrelated pending saves survive. */
export function cancelViewPrefsSave(screenKey: string): void {
  _sharedRefs.get(screenKey)?.cancelPendingSave();
}

/** Leave a kept (failed-reapply) entry inert: no timer under its old key. */
export function suppressViewPrefsSave(screenKey: string): void {
  const entry = _sharedRefs.get(screenKey);
  if (!entry) return;
  // Already consumed on a successful reapply — nothing left to suppress.
  if (!entry.peekDeferred()) return;
  entry.cancelPendingSave();
  entry.suppress();
}

/**
 * Write every queued view-pref save to disk before a backend character op.
 * Dispatch is sequential (disk ordering must not be left to chance) and every
 * write already in flight is awaited, including timers that already fired.
 */
export async function flushViewPrefsSaves(): Promise<void> {
  if (writeFailure) throw new Error(writeFailure);
  // Direct settings writers can dispatch a save without a useViewPrefs timer;
  // drain those too before the backend rewrites settings. A failed save is a
  // hard stop — the lifecycle op must not proceed on an unsaved prefs state.
  if (!(await flushSettingsSaves())) {
    // A blocked pending write is safely deferred; still convert entry timers to
    // deferred state instead of aborting before the entry loop.
    if (!hasBlockedDeferredWrite()) {
      writeFailureSeq++;
      writeFailure = writeFailure ?? "settings save failed";
      throw new Error(writeFailure);
    }
  }
  for (const entry of [..._sharedRefs.values()]) {
    await entry.flushPendingSave();
  }
  while (_inFlight.size > 0) {
    const results = await Promise.all([..._inFlight]);
    if (results.some((ok) => !ok)) {
      writeFailureSeq++;
      writeFailure = writeFailure ?? "settings save failed";
    }
  }
  // Entry flush awaits can let a direct writer dispatch a fresh save; re-drain
  // so nothing stale is in flight when the backend op starts.
  if (!(await flushSettingsSaves())) {
    writeFailureSeq++;
    writeFailure = writeFailure ?? "settings save failed";
  }
  // The slot-retry IPC can expire a timer that was armed during the entry
  // flushes; drain again until quiescent before the caller suspends.
  while (_inFlight.size > 0) {
    const results = await Promise.all([..._inFlight]);
    if (results.some((ok) => !ok)) {
      writeFailureSeq++;
      writeFailure = writeFailure ?? "settings save failed";
    }
  }
  if (writeFailure) throw new Error(writeFailure);
}

/**
 * Reapply an in-window deferred update against the freshly reloaded store,
 * writing it under `targetKey` rather than the entry's own (possibly old) key.
 */
export async function flushDeferredViewPrefsTo(
  screenKeys: string[],
  targetKey: string,
): Promise<void> {
  const store = useSettingsStore();
  for (const key of screenKeys) {
    const entry = _sharedRefs.get(key);
    const snapshot = entry?.peekDeferred();
    if (!snapshot) continue;
    const seq = entry!.deferredSeqNow();
    const allPrefs = { ...(store.settings.viewPreferences ?? {}) };
    // Merge the delta into the target's current value; never replace it with a
    // full snapshot taken before the backend migration.
    allPrefs[targetKey] = {
      ...(allPrefs[targetKey] ?? {}),
      ...snapshot,
    };
    if (!(await store.updateSettings({ viewPreferences: allPrefs }, true))) {
      throw new Error("settings save failed");
    }
    // Consume only after the save succeeds and no newer update landed during
    // the IPC; a suppressed entry becomes writable again after a real retry.
    entry?.consumeDeferredIfUnchanged(seq);
    entry?.unsuppress();
  }
}

export function suspendViewPrefsSaves(): void {
  suspensionCount++;
  // Baseline on persisted state: an unflushed hide is still a delta, even if
  // its timer was blocked or armed during the flush.
  const persisted = getPersistedViewPreferences();
  for (const key of _sharedRefs.keys()) {
    _baselines.set(key, { ...(persisted[key] ?? {}) });
  }
}

/** Hold writes during the backend op; deferred saves re-arm against fresh prefs. */
export function resumeViewPrefsSaves(
  discardDeferred = false,
  discardKeys?: string[],
): void {
  suspensionCount = Math.max(0, suspensionCount - 1);
  if (suspensionCount > 0) return;
  for (const entry of [..._sharedRefs.values()]) {
    const inScope = !discardKeys || discardKeys.includes(entry.screenKey);
    if (discardDeferred && inScope) entry.dropDeferredSave();
    else entry.resumeDeferredSave();
  }
}

export function useViewPrefs<T extends Record<string, unknown>>(
  screenKey: string,
  defaults: T,
): { prefs: Ref<T>; update: (partial: Partial<T>) => void } {
  // Return existing shared instance if one already exists for this key
  if (_sharedRefs.has(screenKey)) {
    return _sharedRefs.get(screenKey) as {
      prefs: Ref<T>;
      update: (partial: Partial<T>) => void;
    };
  }

  const settingsStore = useSettingsStore();
  let debounceTimer: ReturnType<typeof setTimeout> | null = null;
  let deferred = false;
  // Terminal: a kept entry from a failed reapply must never re-arm under its
  // old key (which the backend just migrated/purged).
  let suppressed = false;
  function markDeferred(): void {
    if (suppressed) return;
    deferredSeq++;
    deferred = true;
  }

  // Read existing prefs or use defaults
  const stored = settingsStore.settings.viewPreferences?.[screenKey] as
    Partial<T> | undefined;
  const initial = { ...defaults, ...(stored ?? {}) } as T;
  const prefs = ref(initial) as Ref<T>;

  // Always built at write time from the live store, never from a captured
  // snapshot: a backend rename/delete may have changed viewPreferences since.
  async function writeNow(): Promise<void> {
    // A suppressed (failed-reapply) entry must never write under its old key.
    if (suppressed) return;
    const failureSeq = writeFailureSeq;
    const deferredAtStart = deferredSeq;
    const allPrefs = { ...(settingsStore.settings.viewPreferences ?? {}) };
    allPrefs[screenKey] = { ...prefs.value };
    const saving = settingsStore
      .updateSettings({ viewPreferences: allPrefs })
      .finally(() => _inFlight.delete(saving));
    _inFlight.add(saving);
    if (!(await saving)) {
      writeFailure = writeFailure ?? "settings save failed";
      writeFailureSeq++;
      // Preserve the pending change so the next prepare can retry it.
      markDeferred();
      throw new Error(writeFailure);
    }
    // A slower earlier success must not erase a later failure or a newer
    // deferred update.
    if (writeFailureSeq === failureSeq) writeFailure = null;
    if (deferredSeq === deferredAtStart) deferred = false;
  }

  // Clearing the timer must not discard a deferred update: a second prepare()
  // would otherwise silently drop what the first op held back.
  function cancelPendingSave(): void {
    if (debounceTimer) clearTimeout(debounceTimer);
    debounceTimer = null;
  }

  function scheduleSave() {
    cancelPendingSave();
    debounceTimer = setTimeout(() => {
      debounceTimer = null;
      if (suppressed) return;
      if (suspensionCount > 0) {
        markDeferred();
        return;
      }
      void writeNow().catch((e) => console.error("view prefs save failed:", e));
    }, 500);
  }

  function update(partial: Partial<T>) {
    prefs.value = { ...prefs.value, ...partial };
    if (suspensionCount > 0) {
      markDeferred();
      return;
    }
    scheduleSave();
  }

  function flushPendingSave(): Promise<void> {
    if (suppressed) return Promise.resolve();
    const hadTimer = debounceTimer !== null;
    cancelPendingSave();
    // A timer-only pending write must survive an overlapping prepare() that
    // suspends before this flush lands.
    if (hadTimer && suspensionCount > 0) markDeferred();
    if (suspensionCount > 0) return Promise.resolve();
    // A blocked gate cannot accept a retry; leave the write deferred until the
    // reload clears the block, otherwise prepare would deadlock on writeNow.
    if (hasSettingsSaveBlock()) {
      markDeferred();
      return Promise.resolve();
    }
    // A write that failed earlier left `deferred` set with no timer; retry it.
    if (hadTimer || deferred) return writeNow();
    return Promise.resolve();
  }

  function resumeDeferredSave() {
    if (!deferred || suppressed) return;
    deferred = false;
    scheduleSave();
  }

  // Only used when a reload failed and re-arming would write a stale snapshot.
  function dropDeferredSave() {
    // Suppressed entries retain a peekable snapshot for explicit retry.
    if (suppressed) return;
    deferred = false;
  }

  function peekDeferred(): any | null {
    if (!deferred) return null;
    // Delta only: a stale full snapshot must never overwrite a migrated key.
    const base = _baselines.get(screenKey) ?? {};
    const delta = Object.fromEntries(
      Object.entries(prefs.value).filter(
        ([key, value]) => JSON.stringify(value) !== JSON.stringify(base[key]),
      ),
    );
    return Object.keys(delta).length > 0 ? delta : null;
  }

  function consumeDeferred(): void {
    deferred = false;
  }

  function deferredSeqNow(): number {
    return deferredSeq;
  }

  function consumeDeferredIfUnchanged(seq: number): void {
    if (deferredSeq !== seq) return;
    deferred = false;
  }

  function suppress(): void {
    suppressed = true;
    // Keep the deferred snapshot peekable so a later reapply under the NEW key
    // can retry it; no timer/write path can consume it while suppressed.
  }

  function unsuppress(): void {
    suppressed = false;
  }

  _sharedRefs.set(screenKey, {
    screenKey,
    prefs,
    update,
    cancelPendingSave,
    flushPendingSave,
    resumeDeferredSave,
    dropDeferredSave,
    peekDeferred,
    consumeDeferred,
    consumeDeferredIfUnchanged,
    deferredSeqNow,
    suppress,
    unsuppress,
  });

  return { prefs, update };
}
