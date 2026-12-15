import { ref, type Ref } from "vue";
import { useSettingsStore } from "../stores/settingsStore";

/** Shared ref cache so multiple components using the same screenKey share reactive state. */
const _sharedRefs = new Map<
  string,
  { prefs: Ref<any>; update: (partial: any) => void }
>();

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
  let retries = 0;
  const maxRetries = 2;

  // Read existing prefs or use defaults
  const stored = settingsStore.settings.viewPreferences?.[screenKey] as
    Partial<T> | undefined;
  const initial = { ...defaults, ...(stored ?? {}) } as T;
  const prefs = ref(initial) as Ref<T>;

  function saveNow() {
    void settingsStore
      .updateViewPrefs(screenKey, { ...prefs.value })
      .catch((e) => {
        if (retries < maxRetries) {
          retries++;
          debounceTimer = setTimeout(saveNow, 500 * retries);
        } else {
          // Re-arming exhausted: surface the failure so the unsaved prefs are
          // not silently left as saved for the rest of the session.
          settingsStore.lastSaveError = `Could not save ${screenKey} preferences: ${e instanceof Error ? e.message : String(e)}`;
          console.error("view-pref save failed after retries:", e);
        }
      });
  }

  function update(partial: Partial<T>) {
    prefs.value = { ...prefs.value, ...partial };
    retries = 0;

    // Debounced save to avoid write storms. Only this key's value is carried;
    // on a CAS retry it is rebased onto the fresh map for that one key.
    if (debounceTimer) clearTimeout(debounceTimer);
    debounceTimer = setTimeout(saveNow, 500);
  }

  _sharedRefs.set(screenKey, { prefs, update });

  return { prefs, update };
}
