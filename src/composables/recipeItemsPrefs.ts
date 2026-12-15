import { useSettingsStore } from "../stores/settingsStore";
import {
  useViewPrefs,
  evictViewPrefs,
  cancelViewPrefsSave,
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
  return [
    recipeItemsPrefsKey(id.character, id.server),
    // Pre-escaping key shape, for in-session refs from older builds.
    `${PREFIX}${id.character}@${id.server}`,
  ];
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
 * Bring the in-memory prefs in line with a backend rename/delete/add.
 * Reload FIRST: evicting before the reload lets a re-resolved computed cache a
 * entry built from the stale store, which would write the old key back later.
 * Only the affected keys' queued writes are cancelled; unrelated prefs keep
 * their pending debounced saves.
 */
export async function refreshRecipeItemsHiddenPrefs(
  identities: Identity[],
): Promise<void> {
  const keys = identities.flatMap(keysFor);
  for (const key of keys) cancelViewPrefsSave(key);
  await useSettingsStore().reloadViewPreferences();
  for (const key of keys) {
    _cache.delete(key);
    evictViewPrefs(key);
    for (const listener of _evictionListeners) listener(key);
  }
}
