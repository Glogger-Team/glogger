/**
 * Display copy and formatting for the live incoming damage view.
 * The scope note and empty states keep the view honest: only incoming
 * non-fatal damage on the active player from live combat lines is shown —
 * no past history, and no claim about damage dealt to enemies.
 */

export const LIVE_DAMAGE_SCOPE_NOTE =
  "Non-fatal hits on you only, captured live since chat log watching started (not app start). If watching started mid-session, earlier combat lines from today may appear. Not saved — cleared on Reset session, character switch, or restart. Fatal blows are listed under Recent deaths, not here. Damage you deal to enemies is not tracked.";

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
    ? "No incoming non-fatal hits this session yet — a quiet chat log is not proof of no damage. Fatal blows are listed under Recent deaths instead."
    : "No live combat events yet — turn on chat log watching and start fighting. Incoming non-fatal damage appears only from live chat lines since chat log watching started; past hits are not loaded.";
}
