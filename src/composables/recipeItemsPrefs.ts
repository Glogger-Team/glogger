import {
  useViewPrefs,
  evictViewPrefs,
  cancelPendingViewPrefsSaves,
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

type HiddenPrefsEntry = ReturnType<typeof useViewPrefs<HiddenKnownPrefs>>;

const _cache = new Map<string, HiddenPrefsEntry>();
const _evictionListeners = new Set<(key: string) => void>();

function escapeIdentityPart(value: string): string {
  return value.replace(/%/g, "%25").replace(/@/g, "%40");
}

export function recipeItemsPrefsKey(character: string, server: string): string {
  return `${PREFIX}${escapeIdentityPart(character)}@${escapeIdentityPart(server)}`;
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

/** Drop both the cached ref and the shared ref so the next read is fresh. */
export function evictRecipeItemsHiddenPrefs(
  character: string,
  server: string,
): void {
  // No queued write may survive into the settings reload and clobber the
  // migrated/purged key on disk.
  cancelPendingViewPrefsSaves();
  // Include the pre-escaping key shape so in-session refs from older builds are
  // evicted too; the backend migration/purge touches the escaped key only.
  const keys = [
    recipeItemsPrefsKey(character, server),
    `${PREFIX}${character}@${server}`,
  ];
  for (const key of keys) {
    _cache.delete(key);
    evictViewPrefs(key);
    for (const listener of _evictionListeners) listener(key);
  }
}
