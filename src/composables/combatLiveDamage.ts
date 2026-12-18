/**
 * Display copy and formatting for the live-only incoming damage view.
 * The scope note and empty states must keep the view honest: only incoming
 * damage on the active player from the live `[Combat]` stream is shown — no
 * backfill, no persisted history, and no claim about damage dealt to enemies.
 */

export const LIVE_DAMAGE_SCOPE_NOTE =
  "Incoming damage on you only, from live chat combat lines since app start or Reset live. No backfill or persisted history; cleared on Reset live, character switch, or restart. Per-attacker damage you deal to enemies is not parsed from Chat.log.";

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
    ? "No incoming damage captured in this live session yet — a quiet chat log is not proof of no damage. Only live hits since app start or Reset live appear here (no backfill)."
    : "No live combat events yet — incoming damage appears only from live chat lines since app start or Reset live. Nothing is backfilled or persisted.";
}
