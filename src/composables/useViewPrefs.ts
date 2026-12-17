import { ref, effectScope, watch, type Ref } from "vue";
import {
  useSettingsStore,
  viewPrefsWriteKey,
} from "../stores/settingsStore.ts";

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
  let appliedInstallGeneration = settingsStore.installGeneration;
  const maxRetries = 2;

  // Read existing prefs or use defaults
  const stored = settingsStore.settings.viewPreferences?.[screenKey] as
    Partial<T> | undefined;
  const initial = { ...defaults, ...(stored ?? {}) } as T;
  const prefs = ref(initial) as Ref<T>;

  // App.vue creates "app" prefs before settings load, and a forced reload
  // after catch-up installs a second authoritative snapshot. Re-seed on every
  // accepted install so already-created shared refs follow it too. The watcher
  // lives in a detached scope: _sharedRefs outlives the first consumer's setup
  // scope, so an unmounted first consumer must not stop future re-seeds.
  function reseedFromSettings() {
    const persisted = settingsStore.settings.viewPreferences?.[screenKey] as
      Partial<T> | undefined;
    const next = { ...defaults, ...(persisted ?? {}) } as T;
    if (JSON.stringify(next) !== JSON.stringify(prefs.value)) {
      prefs.value = next;
    }
    appliedInstallGeneration = settingsStore.installGeneration;
  }

  const reseedScope = effectScope(true);
  reseedScope.run(() => {
    watch(
      [() => settingsStore.isLoaded, () => settingsStore.installGeneration],
      () => {
        if (!settingsStore.isLoaded) return;
        // A pre-load or in-flight update is still pending: its generation wins.
        if (settledGeneration !== generation) return;
        reseedFromSettings();
      },
    );
  });

  function clearTimers() {
    if (debounceTimer) clearTimeout(debounceTimer);
    if (retryTimer) clearTimeout(retryTimer);
    debounceTimer = null;
    retryTimer = null;
  }

  // An install accepted while an update is in flight is skipped by the watcher
  // (the pending update wins). Once that update settles, reflect any skipped
  // install so a later terminal failure cannot mistake it for an unapplied one.
  function applySkippedInstall() {
    if (settingsStore.installGeneration !== appliedInstallGeneration) {
      reseedFromSettings();
    }
  }

  // Retries are scoped to one update generation: a newer click invalidates
  // both timers and its own sequence, so counters cannot burn across updates.
  function saveNow(gen: number, retries: number) {
    if (gen !== generation) return;
    void settingsStore
      .updateViewPrefs(screenKey, { ...prefs.value })
      .then((result) => {
        if (gen !== generation) return;
        if (result.ok || result.superseded) {
          settledGeneration = gen;
          applySkippedInstall();
          return;
        }
        if (retries < maxRetries) {
          clearTimeout(retryTimer ?? undefined);
          const next = retries + 1;
          retryTimer = setTimeout(() => {
            retryTimer = null;
            saveNow(gen, next);
          }, 500 * next);
        } else {
          // Terminal failure: the update is no longer pending, so a later
          // authoritative install must be allowed to re-seed the shared ref.
          settledGeneration = gen;
          applySkippedInstall();
          const message = `Could not save ${screenKey} preferences after ${maxRetries} retries: ${result.error}`;
          settingsStore.setSaveError(viewPrefsWriteKey(screenKey), message);
          console.error(message);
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
