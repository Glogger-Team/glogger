export type CombatLogKind = "kill" | "death" | "level" | "wisdom";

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
