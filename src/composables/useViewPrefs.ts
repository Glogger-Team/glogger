import { ref, watch, type Ref } from "vue";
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
  let retryTimer: ReturnType<typeof setTimeout> | null = null;
  let generation = 0;
  let settledGeneration = 0;
  const maxRetries = 2;

  // Read existing prefs or use defaults
  const stored = settingsStore.settings.viewPreferences?.[screenKey] as
    Partial<T> | undefined;
  const initial = { ...defaults, ...(stored ?? {}) } as T;
  const prefs = ref(initial) as Ref<T>;

  // App.vue creates "app" prefs before settings load; re-seed once the
  // authoritative backend settings arrive so currentView is restored.
  watch(
    () => settingsStore.isLoaded,
    (loaded) => {
      // A pre-load update is still pending: its generation must win.
      if (!loaded || settledGeneration !== generation) return;
      const persisted = settingsStore.settings.viewPreferences?.[screenKey] as
        Partial<T> | undefined;
      prefs.value = { ...defaults, ...(persisted ?? {}) } as T;
    },
  );

  function clearTimers() {
    if (debounceTimer) clearTimeout(debounceTimer);
    if (retryTimer) clearTimeout(retryTimer);
    debounceTimer = null;
    retryTimer = null;
  }

  // Retries are scoped to one update generation: a newer click invalidates
  // both timers and its own sequence, so counters cannot burn across updates.
  function saveNow(gen: number, retries: number) {
    if (gen !== generation) return;
    const bannerSeqAtStart = settingsStore.saveErrorSeq;
    void settingsStore
      .updateViewPrefs(screenKey, { ...prefs.value }, () => gen === generation)
      .then(() => {
        if (gen !== generation) return;
        settledGeneration = gen;
        // A later successful save resolves the previously surfaced failure,
        // unless another writer replaced the banner while this save ran.
        if (settingsStore.saveErrorSeq === bannerSeqAtStart) {
          settingsStore.saveError = "";
        }
      })
      .catch((e) => {
        if (gen !== generation) return;
        if (retries < maxRetries) {
          if (retryTimer) clearTimeout(retryTimer);
          const next = retries + 1;
          retryTimer = setTimeout(() => {
            retryTimer = null;
            saveNow(gen, next);
          }, 500 * next);
        } else {
          settingsStore.saveError = `Could not save ${screenKey} preferences after ${maxRetries} retries: ${e instanceof Error ? e.message : String(e)}`;
          settingsStore.saveErrorSeq += 1;
          console.error(
            `Could not save ${screenKey} preferences after ${maxRetries} retries:`,
            e,
          );
        }
      });
  }

  function update(partial: Partial<T>) {
    prefs.value = { ...prefs.value, ...partial };
    generation++;
    clearTimers();
    const gen = generation;

    // Debounced save to avoid write storms. Only this key's value is carried;
    // on a CAS retry it is rebased onto the fresh map for that one key.
    debounceTimer = setTimeout(() => {
      debounceTimer = null;
      saveNow(gen, 0);
    }, 500);
  }

  // Flush a pending debounce when the page is hidden/going away so the
  // last change is not lost inside the 500ms window. Best-effort:
  // pagehide does not fire on every abrupt termination.
  if (typeof document !== "undefined" && typeof window !== "undefined") {
    const flushOnHide = () => {
      if (!debounceTimer && !retryTimer) return;
      clearTimers();
      saveNow(generation, 0);
    };
    document.addEventListener("visibilitychange", () => {
      if (document.visibilityState === "hidden") flushOnHide();
    });
    window.addEventListener("pagehide", flushOnHide);
  }

  _sharedRefs.set(screenKey, { prefs, update });

  return { prefs, update };
}
