import type { ChatCombatEvent } from "./chat.specta";

export type CombatLogKind = "kill" | "death" | "level" | "wisdom";

/**
 * Live-only non-fatal damage on the active player (`damage-on-player` event).
 * Derived from the specta-generated union so the `kind: "DamageOnPlayer"`
 * serde discriminator stays in sync with the Rust payload.
 */
export type DamageOnPlayerPayload = Extract<
  ChatCombatEvent,
  { kind: "DamageOnPlayer" }
>;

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
