/**
 * Combat live-session UTC window helper.
 *
 * Session timestamps from the backend contract are space-format naive UTC
 * (`YYYY-MM-DD HH:MM:SS`); the summary read takes the same contract on both
 * bounds. `startedAt` comes from `combatStore` (first live event, cleared by
 * Reset), and the end bound is the current UTC instant truncated to seconds.
 * Inverted windows (client clock behind a log stamp) pass through unchanged:
 * the backend returns an empty summary for those instead of inventing rows.
 */

export interface CombatSessionWindow {
  startTs: string;
  endTs: string;
}

const CONTRACT_TIMESTAMP = /^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$/;

/** Format a Date as the backend's space-format naive UTC timestamp. */
export function formatUtcContractTimestamp(date: Date): string {
  if (!Number.isFinite(date.getTime())) return "";
  return date.toISOString().slice(0, 19).replace("T", " ");
}

/**
 * Build the backend window for one live combat session. Returns `null` when
 * there is no valid session start (panel hidden) or the clock is invalid.
 */
export function buildCombatSessionWindow(
  startedAt: string | null | undefined,
  now: Date,
): CombatSessionWindow | null {
  const startTs = startedAt?.trim() ?? "";
  if (!CONTRACT_TIMESTAMP.test(startTs)) return null;
  const endTs = formatUtcContractTimestamp(now);
  if (!CONTRACT_TIMESTAMP.test(endTs)) return null;
  return { startTs, endTs };
}
