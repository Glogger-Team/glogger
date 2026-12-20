import type { CombatLogKind } from "../types/combat";

export type CombatLogFilter = "all" | CombatLogKind;

export interface CombatSessionResettable {
  reset(): void;
}

export interface CombatWisdomResettable {
  resetCombatWisdomSession(): void;
}

export function formatLevelUps(
  levels: number,
  lastLevel: number | null,
): string {
  if (levels === 0) return "--";
  return lastLevel != null ? `${levels} → Lv ${lastLevel}` : String(levels);
}

export function eventLogEmptyMessage(filter: CombatLogFilter): string {
  switch (filter) {
    case "kill":
      return "No kills logged this session.";
    case "death":
      return "No deaths logged this session.";
    case "level":
      return "No level-ups logged this session.";
    case "wisdom":
      return "No Combat Wisdom earned this session.";
    default:
      return "No events yet — fight something with chat log watching on.";
  }
}

export function resetCombatSession(
  combat: CombatSessionResettable,
  gameState: CombatWisdomResettable,
): void {
  combat.reset();
  gameState.resetCombatWisdomSession();
}
