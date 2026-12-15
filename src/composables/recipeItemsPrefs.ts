import {
  useSettingsStore,
  suspendSettingsSaves,
  resumeSettingsSaves,
  blockSettingsSaves,
  unblockSettingsSaves,
  clearBlockedOpsForKey,
  clearBlockedOpsForIdentities,
  clearAllBlockedOps,
  clearDirectSaveFailure,
  hasBlockedDeferredWrite,
  getPersistedViewPreferences,
} from "../stores/settingsStore";
import {
  useViewPrefs,
  evictViewPrefs,
  cancelViewPrefsSave,
  flushViewPrefsSaves,
  flushDeferredViewPrefsTo,
  suspendViewPrefsSaves,
  resumeViewPrefsSaves,
  suppressViewPrefsSave,
  clearPrefsWriteFailure,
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
// The block symbol is minted in prepare and consumed by the matching complete;
// a fresh Symbol in complete would never unblock a failed op.
const _pendingOps = new Map<string, symbol>();

function opKey(identities: Identity[]): string {
  // JSON encoding prevents an unescaped "|" in a name from forging a key.
  return JSON.stringify(identities.flatMap(keysFor));
}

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
export async function prepareRecipeItemsPrefsSync(
  identities: Identity[],
): Promise<void> {
  // Flush while writes are still allowed, THEN snapshot: a just-flushed hide
  // is backend state at reload and must not look like an in-window change.
  // A latched failure must not outlive this op: the caller skips complete when
  // prepare throws, so clear it here before aborting.
  try {
    await flushViewPrefsSaves();
  } catch (e) {
    if (!hasBlockedDeferredWrite()) {
      _pendingOps.delete(opKey(identities));
      clearPrefsWriteFailure();
      clearDirectSaveFailure();
      throw e;
    }
    // Blocked pending write: the slot is kept. Continue so complete can reload,
    // merge the direct write and retry the slot — otherwise the gate wedges.
  }
  // Deep-clone before gating: direct writers mutate nested arrays in place, and
  // a clone throw must happen before either suspension refcount is taken.
  // Under a blocked pending write the live store contains an unsaved mutation;
  // baseline on the last persisted state so the reload merge preserves it.
  const baseline = hasBlockedDeferredWrite()
    ? getPersistedViewPreferences()
    : useSettingsStore().settings.viewPreferences;
  const snapshot = Object.fromEntries(
    Object.entries(baseline).map(([key, value]) => [
      key,
      JSON.parse(JSON.stringify(value)) as Record<string, unknown>,
    ]),
  );
  // Only register the op after the snapshot is safely built.
  _pendingOps.set(opKey(identities), Symbol("recipe-prefs-op"));
  suspendViewPrefsSaves();
  suspendSettingsSaves(snapshot);
}

/**
 * Call AFTER the backend op. Reload first, then evict + notify in a finally so
 * a failed reload never leaves stale refs behind. Release both refcounts even
 * on failure; only a successful reload re-arms deferred saves, otherwise they
 * are dropped rather than writing a stale snapshot.
 */
export async function completeRecipeItemsPrefsSync(
  identities: Identity[],
  reapplyTargetKey?: string,
): Promise<string | null> {
  const keys = identities.flatMap(keysFor);
  const key = opKey(identities);
  const op = _pendingOps.get(key) ?? Symbol("recipe-prefs-op");
  _pendingOps.delete(key);
  let warning: string | null = null;
  let reloaded = false;
  let reapplyAttempted = false;
  let reapplySucceeded = false;
  try {
    await useSettingsStore().reloadViewPreferences();
    reloaded = true;
    // Unblock BEFORE reapplying: a prior failed op's block must not make the
    // reapply save throw with the deferred snapshot already consumed.
    unblockSettingsSaves(op);
    clearBlockedOpsForKey(key);
    clearBlockedOpsForIdentities(keys);
    // Any clean reload means the store is authoritative again. A block keyed
    // to a deleted/non-reoperable identity must not freeze saves forever.
    clearAllBlockedOps();
    clearPrefsWriteFailure();
    clearDirectSaveFailure();
    // An in-window hide/restore must land under the NEW key on rename — not
    // resurrect the old key via the old entry's screen key.
    if (reapplyTargetKey) {
      reapplyAttempted = true;
      await flushDeferredViewPrefsTo(keys, reapplyTargetKey);
      reapplySucceeded = true;
    }
  } catch (e) {
    warning = e instanceof Error ? e.message : String(e);
    console.error("[recipeItemsPrefs] reload/reapply failed:", e);
    // A reapply failure happens AFTER a successful reload — do not re-block.
    if (!reapplyAttempted) blockSettingsSaves(op, key);
  } finally {
    // Evict on a clean reload or a successful reapply: cached entries must
    // never outlive the lifecycle op. Only a FAILED reapply keeps its entry so
    // the deliberately unconsumed in-window hide/restore survives.
    if (!reapplyAttempted || reapplySucceeded) {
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
    }
    // Always release both refcounts — a failed reload must not strand the gate.
    // Await the pending settings save FIRST so a re-armed 500ms view-prefs timer
    // cannot race it.
    // Separate guards: a failed settings flush must not skip the view-prefs
    // decrement (the sole place that releases that suspension).
    let settingsResumeOk = false;
    try {
      await resumeSettingsSaves(!reloaded);
      settingsResumeOk = true;
    } catch (e) {
      console.error("[recipeItemsPrefs] settings gate release failed:", e);
      warning = warning ?? (e instanceof Error ? e.message : String(e));
    }
    // A successful resume persisted the pending state; never leave a successful
    // reload blocked just because a later reapply threw.
    if (reloaded && settingsResumeOk) {
      unblockSettingsSaves(op);
      clearBlockedOpsForKey(key);
      clearBlockedOpsForIdentities(keys);
      clearDirectSaveFailure();
    }
    // A kept entry (failed reapply) must not re-arm under the OLD key — that
    // would resurrect the prefs entry the backend rename just migrated away.
    // Leave it inert for an explicit retry instead.
    if (reapplyAttempted && !reapplySucceeded) {
      for (const key of keys) {
        // Never inert-ize the live target identity — it must stay writable.
        if (key === reapplyTargetKey) continue;
        suppressViewPrefsSave(key);
      }
    }
    try {
      // Discard only lifecycle keys; unrelated in-window toggles stay deferred.
      resumeViewPrefsSaves(!reloaded, keys);
    } catch (e) {
      console.error("[recipeItemsPrefs] view-prefs gate release failed:", e);
      warning = warning ?? (e instanceof Error ? e.message : String(e));
    }
  }
  return warning;
}
