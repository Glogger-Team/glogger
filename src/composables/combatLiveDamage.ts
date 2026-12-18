/**
 * Display copy and formatting for the live-only incoming damage view.
 * The scope note and empty states must keep the view honest: only incoming
 * damage on the active player from the live `[Combat]` stream is shown — no
 * backfill, no persisted history, and no claim about damage dealt to enemies.
 */

export const LIVE_DAMAGE_SCOPE_NOTE =
  "Incoming damage on you only (non-fatal hits), from live chat combat lines since chat tailing started or Reset live. Enabling chat tailing mid-session can include earlier lines from today's chat log; fatal killing blows are recorded as deaths, not here. No backfill or persisted history; cleared on Reset live, character switch, or restart. Per-attacker damage you deal to enemies is not parsed from Chat.log.";

export function formatDamageAmount(
  healthDamage: number,
  armorDamage: number,
): string {
  const parts: string[] = [];
  if (healthDamage > 0) parts.push(`${healthDamage.toLocaleString()} health`);
  if (armorDamage > 0) parts.push(`${armorDamage.toLocaleString()} armor`);
  return parts.length > 0 ? parts.join(", ") : "0 damage";
}

export function liveDamageEmptyMessage(hasLiveSession: boolean): string {
  return hasLiveSession
    ? "No incoming non-fatal damage captured in this live session yet — a quiet chat log is not proof of no damage. Only live hits since chat tailing started or Reset live appear here (no backfill; fatal killing blows are recorded as deaths, not here)."
    : "No live combat events yet — incoming non-fatal damage appears only from live chat lines since chat tailing started or Reset live (fatal killing blows are recorded as deaths, not here). Nothing is backfilled or persisted.";
}
