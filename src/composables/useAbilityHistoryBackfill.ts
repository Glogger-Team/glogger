/**
 * Bounded per-identity history import for the cow-curse abilities
 * (pooping / self-milking) plus incoming player milkings (`milked_by`).
 *
 * Poop / self-milk lines only ever appear as `[Combat]` lines, and
 * `"X has milked you."` only ever appears as a `[Status]` line; both channels
 * are excluded from `chat_messages`, so nothing was stored anywhere and
 * position-based chat scans had already run to EOF before the features
 * existed. The backend command sweeps every archived `Chat-*.log` (hundreds
 * of MB — it pre-filters lines, so it is seconds not minutes), so this
 * composable serialises it: the first surface that needs the history triggers
 * a scan, and every other surface (Character → Stats' Dungcrafting group,
 * Dashboard → Milking Timers' self-milked counter) just watches `scanning` /
 * `lastError` and refreshes from the DB afterwards.
 *
 * Callers ask on mount, never "only while my counter reads 0" — a single live
 * event arriving before the first scan would then freeze the rest of the archive
 * out forever.
 *
 * Attempt state is bounded per remembered identity: each character/server gets
 * at most two attempts (one retry after a failure; success stops rescans), and
 * only the most recent {@link MAX_REMEMBERED_IDENTITIES} settled identities are
 * remembered (LRU). An identity evicted from that cache starts a fresh attempt
 * epoch when revisited.
 */

import { ref } from "vue";
import { invoke } from "@tauri-apps/api/core";

/** True while the archive scan runs, so callers can show progress. */
export const scanning = ref(false);

/**
 * Why the last scan failed, or `null`. Surfaced by the callers (a silently empty
 * counter is indistinguishable from "you have no archived ability events").
 */
export const lastError = ref<string | null>(null);

/**
 * Attempts made per remembered identity in the current LRU epoch (eviction
 * starts a fresh epoch on the next visit). Keyed per character/server, not per
 * session: the command only imports the character it is given, so a
 * session-wide flag would starve every character after the first.
 */
interface BackfillAttemptState {
  attempts: number;
  /** True when the last attempt failed, so the identity may use its one retry. */
  failed: boolean;
}

/** Settled per-identity states, bounded as an LRU of remembered identities. */
const attemptStates = new Map<string, BackfillAttemptState>();

/** In-flight scans live outside the capped LRU so active work cannot overflow it. */
const activeAttempts = new Map<string, BackfillAttemptState>();

/** Stop after this many attempts per remembered identity (until it is evicted). */
const MAX_ATTEMPTS = 2;

/** Cap settled remembered identities so switching through many characters cannot
 *  grow the attempt map without bound. Oldest settled identities are evicted first. */
export const MAX_REMEMBERED_IDENTITIES = 64;

function rememberIdentity(key: string): BackfillAttemptState | undefined {
  const existing = attemptStates.get(key);
  if (!existing) return undefined;
  // Refresh recency so the active identity survives eviction.
  attemptStates.delete(key);
  attemptStates.set(key, existing);
  return existing;
}

function storeSettledIdentity(key: string, state: BackfillAttemptState) {
  attemptStates.delete(key);
  while (attemptStates.size >= MAX_REMEMBERED_IDENTITIES) {
    const oldest = attemptStates.keys().next().value;
    if (oldest === undefined) break;
    attemptStates.delete(oldest);
  }
  attemptStates.set(key, state);
}

/** Result of the scan (counts of newly recorded events). */
export interface AbilityHistoryBackfillResult {
  files_scanned: number;
  files_skipped: number;
  poops_recorded: number;
  self_milks_recorded: number;
  milked_by_recorded: number;
}

/**
 * Import archived ability history for `char`/`server`.
 *
 * At most {@link MAX_ATTEMPTS} attempts per remembered identity: the first
 * trigger runs the sweep, and if it *failed* the next trigger retries once, so a
 * transient problem self-heals without repeatedly re-reading the whole archive
 * when the cause is permanent (an unconfigured chat-logs directory is the usual
 * one, and retrying cannot fix it). A successful scan ends retries for that
 * remembered identity. The cache holds at most
 * {@link MAX_REMEMBERED_IDENTITIES} settled identities; an evicted identity
 * that is revisited later starts a fresh attempt epoch.
 *
 * Never throws: failures are recorded in {@link lastError} and logged.
 */
export async function ensureAbilityHistory(
  char: string,
  server: string,
): Promise<void> {
  const key = `${char}\u0000${server}`;
  // One attempt already happened and it worked, or its scan is still in flight.
  if (activeAttempts.has(key)) return;
  const state = rememberIdentity(key);
  const made = state?.attempts ?? 0;
  if (made >= MAX_ATTEMPTS) return;
  if (made >= 1 && !state?.failed) return;

  const nextState: BackfillAttemptState = {
    attempts: made + 1,
    failed: false,
  };
  activeAttempts.set(key, nextState);
  scanning.value = true;
  try {
    await invoke<AbilityHistoryBackfillResult>("backfill_ability_history", {
      characterName: char,
      serverName: server,
    });
    lastError.value = null;
  } catch (e) {
    nextState.failed = true;
    lastError.value = String(e);
    console.error("Ability history backfill failed:", e);
  } finally {
    activeAttempts.delete(key);
    storeSettledIdentity(key, nextState);
    scanning.value = false;
  }
}
