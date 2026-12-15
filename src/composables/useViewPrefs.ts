import { ref, type Ref } from "vue";
import { useSettingsStore } from "../stores/settingsStore";

type SharedPrefsEntry = {
  prefs: Ref<any>;
  update: (partial: any) => void;
  cancelPendingSave: () => void;
};

/** Shared ref cache so multiple components using the same screenKey share reactive state. */
const _sharedRefs = new Map<string, SharedPrefsEntry>();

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

/** Cancel all queued writes before a full settings patch (rename/delete). */
export function cancelPendingViewPrefsSaves(): void {
  for (const entry of _sharedRefs.values()) entry.cancelPendingSave();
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

  // Read existing prefs or use defaults
  const stored = settingsStore.settings.viewPreferences?.[screenKey] as
    Partial<T> | undefined;
  const initial = { ...defaults, ...(stored ?? {}) } as T;
  const prefs = ref(initial) as Ref<T>;

  function cancelPendingSave() {
    if (debounceTimer) clearTimeout(debounceTimer);
    debounceTimer = null;
  }

  function update(partial: Partial<T>) {
    prefs.value = { ...prefs.value, ...partial };

    // Debounced save to avoid write storms
    cancelPendingSave();
    debounceTimer = setTimeout(() => {
      const allPrefs = { ...(settingsStore.settings.viewPreferences ?? {}) };
      allPrefs[screenKey] = { ...prefs.value };
      settingsStore.updateSettings({ viewPreferences: allPrefs });
    }, 500);
  }

  _sharedRefs.set(screenKey, { prefs, update, cancelPendingSave });

  return { prefs, update };
}
