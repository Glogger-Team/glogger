import {
  useSettingsStore,
  suspendSettingsSaves,
  resumeSettingsSaves,
} from "../stores/settingsStore";
import {
  useViewPrefs,
  evictViewPrefs,
  cancelViewPrefsSave,
  flushViewPrefsSaves,
  suspendViewPrefsSaves,
  resumeViewPrefsSaves,
} from "./useViewPrefs";

/**
 * Per-character hidden-item prefs for the Recipe Items widget. The key shape
 * mirrors `recipe_hidden_pref_key` in setup_commands.rs, including the '%'/'@'
 * escaping, so the backend rename/delete lifecycle and the frontend agree on
 * exactly one persisted entry per identity.
 */
const PREFIX = "dashboard.recipe-items-known.hidden:";

interface HiddenKnownPrefs {
  [key: string]: unknown;
  hiddenItemIds: number[];
}

interface Identity {
  character: string;
  server: string;
}

type HiddenPrefsEntry = ReturnType<typeof useViewPrefs<HiddenKnownPrefs>>;

const _cache = new Map<string, HiddenPrefsEntry>();
const _evictionListeners = new Set<(key: string) => void>();

function escapeIdentityPart(value: string): string {
  return value.replace(/%/g, "%25").replace(/@/g, "%40");
}

export function recipeItemsPrefsKey(character: string, server: string): string {
  return `${PREFIX}${escapeIdentityPart(character)}@${escapeIdentityPart(server)}`;
}

function keysFor(id: Identity): string[] {
  // Only the escaped shape is ever written or maintained by the backend. A raw
  // fallback could collide with another identity's escaped key, so it is gone.
  return [recipeItemsPrefsKey(id.character, id.server)];
}

export function getRecipeHiddenPrefs(
  character: string,
  server: string,
): HiddenPrefsEntry {
  const key = recipeItemsPrefsKey(character, server);
  let entry = _cache.get(key);
  if (!entry) {
    entry = useViewPrefs<HiddenKnownPrefs>(key, { hiddenItemIds: [] });
    _cache.set(key, entry);
  }
  return entry;
}

/** Lets the widget invalidate computed state when an identity's prefs are evicted. */
export function onRecipeHiddenPrefsEvicted(
  listener: (key: string) => void,
): () => void {
  _evictionListeners.add(listener);
  return () => {
    _evictionListeners.delete(listener);
  };
}

/**
 * Call BEFORE a backend rename/delete/add. Flush all queued view-pref writes
 * (so an in-window hide/restore is not lost) and suspend new saves until the
 * backend op and the subsequent reload finish — a save built from the old
 * snapshot would resurrect a purged key or re-spread the old identity.
 */
export async function prepareRecipeItemsPrefsSync(): Promise<void> {
  // Flush while writes are still allowed, then gate BOTH the useViewPrefs
  // timers and every other settings-save caller for the backend-op window.
  await flushViewPrefsSaves();
  suspendViewPrefsSaves();
  suspendSettingsSaves();
}

/**
 * Call AFTER the backend op. Reload first, then evict + notify in a finally so
 * a failed reload never leaves stale refs behind. Resume deferred saves last,
 * re-armed against the freshly loaded settings.
 */
export async function completeRecipeItemsPrefsSync(
  identities: Identity[],
): Promise<string | null> {
  const keys = identities.flatMap(keysFor);
  let warning: string | null = null;
  let reloaded = false;
  try {
    await useSettingsStore().reloadViewPreferences();
    reloaded = true;
  } catch (e) {
    warning = e instanceof Error ? e.message : String(e);
    console.error("[recipeItemsPrefs] view-pref reload failed:", e);
  } finally {
    for (const key of keys) {
      try {
        cancelViewPrefsSave(key);
        _cache.delete(key);
        evictViewPrefs(key);
        for (const listener of _evictionListeners) listener(key);
      } catch (e) {
        console.error("[recipeItemsPrefs] eviction listener failed:", e);
      }
    }
    // Only release the gate when the reload succeeded. Re-arming saves against
    // a stale store would clobber the backend migration; the warning tells the
    // user to restart instead.
    if (reloaded) {
      resumeViewPrefsSaves();
      await resumeSettingsSaves();
    }
  }
  return warning;
}
