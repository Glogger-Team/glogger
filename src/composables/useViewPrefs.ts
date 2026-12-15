import { ref, type Ref } from "vue";
import { useSettingsStore } from "../stores/settingsStore";

type SharedPrefsEntry = {
  prefs: Ref<any>;
  update: (partial: any) => void;
  cancelPendingSave: () => void;
  flushPendingSave: () => Promise<void>;
  resumeDeferredSave: () => void;
};

/** Shared ref cache so multiple components using the same screenKey share reactive state. */
const _sharedRefs = new Map<string, SharedPrefsEntry>();

// While a character lifecycle op is in flight, no view-pref save may fire: its
// payload would be built from a snapshot the backend has already changed.
let savesSuspended = false;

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

/**
 * Write every queued view-pref save to disk before a backend character op.
 * This is a flush, not a cancel: an unflushed hide/restore would be lost.
 */
export async function flushViewPrefsSaves(): Promise<void> {
  await Promise.all(
    [..._sharedRefs.values()].map((entry) => entry.flushPendingSave()),
  );
}

export function suspendViewPrefsSaves(): void {
  savesSuspended = true;
}

/** Hold writes during the backend op; deferred saves re-arm against fresh prefs. */
export function resumeViewPrefsSaves(): void {
  savesSuspended = false;
  for (const entry of _sharedRefs.values()) entry.resumeDeferredSave();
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

  // Read existing prefs or use defaults
  const stored = settingsStore.settings.viewPreferences?.[screenKey] as
    Partial<T> | undefined;
  const initial = { ...defaults, ...(stored ?? {}) } as T;
  const prefs = ref(initial) as Ref<T>;

  // Always built at write time from the live store, never from a captured
  // snapshot: a backend rename/delete may have changed viewPreferences since.
  function writeNow(): Promise<void> {
    const allPrefs = { ...(settingsStore.settings.viewPreferences ?? {}) };
    allPrefs[screenKey] = { ...prefs.value };
    return settingsStore.updateSettings({ viewPreferences: allPrefs });
  }

  function cancelPendingSave() {
    if (debounceTimer) clearTimeout(debounceTimer);
    debounceTimer = null;
    deferred = false;
  }

  function scheduleSave() {
    cancelPendingSave();
    debounceTimer = setTimeout(() => {
      debounceTimer = null;
      if (savesSuspended) {
        deferred = true;
        return;
      }
      void writeNow();
    }, 500);
  }

  function update(partial: Partial<T>) {
    prefs.value = { ...prefs.value, ...partial };
    if (savesSuspended) {
      deferred = true;
      return;
    }
    scheduleSave();
  }

  function flushPendingSave(): Promise<void> {
    const hadTimer = debounceTimer !== null;
    cancelPendingSave();
    if (!hadTimer || savesSuspended) return Promise.resolve();
    return writeNow();
  }

  function resumeDeferredSave() {
    if (!deferred) return;
    deferred = false;
    scheduleSave();
  }

  _sharedRefs.set(screenKey, {
    prefs,
    update,
    cancelPendingSave,
    flushPendingSave,
    resumeDeferredSave,
  });

  return { prefs, update };
}
