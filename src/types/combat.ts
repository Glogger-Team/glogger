export type CombatLogKind = "kill" | "death" | "level" | "wisdom";

/** Live-only non-fatal damage on the active player (`damage-on-player` event). */
export interface DamageOnPlayerPayload {
  timestamp: string;
  attacker_name: string;
  attacker_entity_id: string;
  ability_name: string;
  health_damage: number;
  armor_damage: number;
  is_crit: boolean;
}

export interface CombatLogEntry {
  timestamp: string;
  kind: CombatLogKind;
  label: string;
  detail?: string;
}

// Read-only live-session loot attribution payloads (generated from the
// `kill_tracking_commands` specta export; snake_case matches the IPC wire).
export type {
  CombatSessionAttributedLoot,
  CombatSessionLootlessKill,
  CombatSessionSummary,
  CombatSessionUnattributedReceipt,
} from "./killTracking.specta";
